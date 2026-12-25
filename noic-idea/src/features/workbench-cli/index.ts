import { Channel } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { call, commands, isTauri } from "@/platform/ipc";
import { useProject } from "@/platform/project";
import { CliError, type Invocation } from "./protocol";

/** The command implementations load only after the first request to this specific window. */
export function activate() {
  if (!isTauri()) return;
  const label = getCurrentWebviewWindow().label;
  if (label !== "main" && !label.startsWith("project-")) return;
  // Long-running tasks stay exclusive; allow targeted status and cancellation while they settle.
  const active=new Map<string,AbortController>();
  const interruptible=new Set(["build.status","build.runs","build.cancel","build.cancelSync","build.stop","debug.sessions","debug.stop","project.info","window.state","gradle.cancelReload","maven.cancelReload","run.stop","run.stopProcess"]);
  const requests = new Channel<string>();
  const reply = (id:number,payload:unknown) => call(commands.workbenchFinish(id,JSON.stringify(payload)));
  requests.onmessage = async message => {
    const request = JSON.parse(message) as Invocation;
    const lane=interruptible.has(request.method) ? request.method : "workbench";
    if (request.window !== label || active.has(lane)) {
      await reply(request.id,{ok:false,error:{code:"busy",message:"The selected window has a request in flight"}});
      return;
    }
    const controller = new AbortController();
    active.set(lane,controller);
    const timer = window.setTimeout(()=>controller.abort(),Math.max(0,request.deadlineMs-Date.now()));
    let response;
    try {
      const { dispatch } = await import("./dispatch");
      const result = await dispatch({...request,signal:controller.signal});
      response = {ok:true,result};
    } catch (e) {
      const error = controller.signal.aborted ? {code:"timeout",message:"No completion before deadline; verify state before retrying"} :
        e instanceof CliError ? {code:e.code,message:e.message,details:e.details} :
        {code:"execution_failed",message:"Command failed; inspect the corresponding local IDE panel"};
      response = {ok:false,error};
    } finally {
      clearTimeout(timer);
      active.delete(lane);
    }
    await reply(request.id,response);
  };
  let connected = false;
  let disposed = false;
  let previous:string|null|undefined;
  const announce=()=>{
    if (!connected || disposed) return;
    const {project,opening,openingPath}=useProject.getState();
    const root=opening||openingPath ? null : project?.root ?? null;
    if (root===previous) return;
    previous=root;
    void call(commands.workbenchReady(root)).catch(error=>console.error("Cannot publish workbench state",error));
  };
  const unsubscribe=useProject.subscribe(announce);
  void call(commands.workbenchConnect(requests)).then(()=>{connected=true;announce();}).catch(error=>console.error("Cannot connect local CLI",error));
  return () => {disposed=true; unsubscribe(); for (const ctl of active.values()) ctl.abort();};
}
