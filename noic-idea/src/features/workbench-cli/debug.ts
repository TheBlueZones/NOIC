import { addBreakpoint, breakpointsOf, flushBreakpoints, removeBreakpoint, toggleTemporaryBreakpoint, updateBreakpoint, useBreakpoints } from "@/features/debugger/breakpoints/store";
import { pausedLineTargets } from "@/features/debugger/editor/smartStep";
import { closeSessionTab, isLive, selectedFrame, sessionSupports, pausedThread, pinSession, resumeExecution, selectFrame, selectSession, selectThread, stopSession, useDebug, type DebugSession } from "@/features/debugger/state";
import { isLive as isRunLive, useRun } from "@/features/run/store";
import { call, commands } from "@/platform/ipc";
import { executeActionOrThrow } from "@/platform/actions";
import { configFor, javaTarget } from "./build";
import { editorFor, offset, reveal } from "./editor";
import { check, command, fail, page, pagination, until, type Context } from "./protocol";

const sessionArg = {session:"integer"} as const;
const sessions = () => Object.values(useDebug.getState().sessions);
const sessionAt = (id:number) => useDebug.getState().sessions[id] ?? fail("no_target","No such debug session in the selected window");
function summary(s: DebugSession) {
  const top = s.frames.find(f=>f.id===s.selectedFrame) ?? s.frames[0];
  return {session:s.id, name:s.name, active:useDebug.getState().active===s.id, pinned:!!s.pinned, frame:top?.id, adapter:s.adapter, status:s.status, reason:s.stopReason, stops:s.stops, thread:pausedThread(s),
    exitCode:s.exitCode, location:top ? {path:top.path,line:top.line+1,column:top.column+1} : null};
}
function paused(id:number) {
  const s = sessionAt(id);
  const thread = pausedThread(s);
  if (s.status!=="paused" || thread===null) fail("unavailable","Session is not paused");
  return {s,thread};
}
function waitStop(ctx: Context,id:number,after=-1) {
  return until(ctx,useDebug.subscribe,()=>{
    const s = sessionAt(id);
    if (s.status === "terminated") return summary(s);
    if (s.status === "paused" && s.stops > after && s.frames.length) return summary(s);
  });
}
function breakpoints(path:string) {
  const {status,muted} = useBreakpoints.getState();
  return {path,muted,items:breakpointsOf(path).map(b=>({line:b.line+1,enabled:b.enabled,temporary:!!b.temporary,verified:status[b.id]?.verified ?? null}))};
}

async function stepTargets(s:DebugSession){
  const frame=selectedFrame(s);
  if (!frame || !sessionSupports("stepInTargets",s)) return [];
  return pausedLineTargets(await call(commands.debugStepInTargets(s.id,frame.id)));
}
function runTo(force:boolean){
  return command("debug",{...sessionArg,path:"string",line:"positive"},async(ctx,{session,path,line})=>{
    if(!path.endsWith(".java")) fail("invalid_arguments","Choose a Java source line");
    const before=paused(session);
    offset(await editorFor(ctx,path),line,1);
    const {s,thread}=paused(session);
    if(before.s.stops!==s.stops || before.thread!==thread) fail("target_changed","Pause changed");
    check(ctx,"debug");
    await resumeExecution(session,()=>call(commands.debugRunTo(session,thread,path,line-1,force)));
    const after=await waitStop(ctx,session,s.stops);
    if(after.location?.path!==path || after.location.line!==line) fail("stopped_elsewhere","Requested line not reached",after);
    return after;
  });
}
const stepCommands={
  "debug.runToCursor":runTo(false),
  "debug.forceRunToCursor":runTo(true),
  "debug.forceStepOver":command("debug",sessionArg,async(ctx,{session})=>{
    const {s,thread}=paused(session);
    await resumeExecution(session,()=>call(commands.debugForceStepOver(session,thread)));
    return waitStop(ctx,session,s.stops);
  }),
  "debug.targets":command("debug",sessionArg,async(_,{session})=>{
    const {s}=paused(session);
    const targets=await stepTargets(s);
    return {session,capable:sessionSupports("stepInTargets",s),targets:targets.map(t=>({id:t.id,label:t.label,line:t.line===null?null:t.line+1,column:t.column===null?null:t.column+1}))};
  }),
  "debug.smartStepInto":command("debug",{...sessionArg,target:"integer?"},async(ctx,{session,target})=>{
    const {s,thread}=paused(session);
    const choices=await stepTargets(s);
    if(choices.length>1 && target===undefined) fail("ambiguous_target","Select a target from debug.targets");
    const choice=target===undefined ? choices[0] : choices.find(c=>c.id===target);
    if(!choice && target!==undefined) fail("no_target","Target is not in the current frame");
    if(paused(session).s.stops!==s.stops || paused(session).thread!==thread || selectedFrame(sessionAt(session))?.id!==selectedFrame(s)?.id)
      fail("target_changed","Debug position changed");
    check(ctx,"debug");
    await resumeExecution(session,()=>call(choice ? commands.debugStepInTarget(session,thread,choice.id) : commands.debugStep(session,thread,"into")));
    return {...await waitStop(ctx,session,s.stops),target:choice?.id??null};
  }),
  "debug.dumpThreads":command("debug",{...sessionArg,...pagination},async(_,{session,offset,limit})=>{
    const state=sessionAt(session);
    if(!isLive(state) || !sessionSupports("jvmMemory",state)) fail("unavailable","JVM thread dump support required");
    const result=await call(commands.debugJvmThreadDump(session));
    if(result.status!=="ready") fail("unavailable","The JVM did not return a thread dump");
    const {parseThreadDump}=await import("@/features/run/threadDump/parse");
    const parsed=parseThreadDump(result.dump.text);
    if(!parsed?.threads.length) fail("not_applied","JVM returned no thread frames");
    const rows=page(parsed.threads,offset,limit);
    return {session,elapsedMs:result.dump.elapsedMs,suspended:result.dump.takenWhileSuspended,deadlocks:parsed.deadlocks.length,
      ...rows,items:rows.items.map(t=>({id:t.number,state:t.state,deadlocked:t.deadlocked,daemon:t.daemon,
        frames:t.frames.filter(line=>line.startsWith("at ")).slice(0,20)}))};
  }),
  "debug.memory.refresh":command("debug",{...sessionArg,...pagination},async(_,{session,offset,limit})=>{
    const state=sessionAt(session);
    if(!isLive(state) || !sessionSupports("jvmMemory",state)) fail("unavailable","JVM memory support required");
    const result=await call(commands.debugJvmMemoryClasses(session));
    if(result.status!=="ready") fail("unavailable","JVM memory snapshot is unavailable",result.reason);
    const snap=result.snapshot;
    const rows=page(snap.rows,offset,limit);
    return {session,source:snap.source,javaVersion:snap.javaVersion,suspended:snap.takenWhileSuspended,elapsedMs:snap.elapsedMs,
      totalInstances:snap.totalInstances,totalBytes:snap.totalBytes,...rows};
  }),
  "debug.reloadChangedClasses":command("debug",sessionArg,async(_,{session})=>{
    const state=sessionAt(session);
    if(!isLive(state) || !sessionSupports("hotCodeReplace",state)) fail("unavailable","HotSwap is not supported by this debug session");
    return call(commands.debugRedefineClasses(session,null,null));
  }),
};

export const debugCommands = {
  ...stepCommands,
  "debug.sessions": command("trusted",{},()=>sessions().map(summary)),
  "debug.breakpoints": command("trusted",{path:"string"},(_,{path})=>breakpoints(path)),
  "debug.breakpoint": command("debug",{path:"string",line:"positive",state:"string"},async(ctx,{path,line,state})=>{
    if (!["enabled","disabled","removed","toggle","toggleEnabled","toggleTemporary"].includes(state)) fail("invalid_arguments","Expected enabled, disabled, removed, toggle, toggleTemporary or toggleEnabled");
    if (useBreakpoints.getState().root !== ctx.project) fail("not_ready","Breakpoint store not ready");
    const source = await editorFor(ctx,path);
    offset(source,line,1);
    const prior = breakpointsOf(path).find(b=>b.line===line-1);
    if(state==="toggleEnabled" && !prior) fail("no_target","No breakpoint on this line");
    if(state==="toggle") state=prior ? "removed" : "enabled";
    if(state==="toggleEnabled") state=prior?.enabled ? "disabled" : "enabled";
    if(state==="toggleTemporary") {
      if(prior && !prior.temporary) fail("confirmation_required","Cannot replace a persistent breakpoint with a temporary one");
      toggleTemporaryBreakpoint(path,line-1);
      state=prior ? "removed" : "enabled";
    }
    else if (state === "removed") { if (prior) removeBreakpoint(path,prior.id); }
    else if (prior) updateBreakpoint(path,prior.id,{enabled:state==="enabled"});
    else addBreakpoint(path,line-1,{enabled:state==="enabled"});
    await flushBreakpoints();
    const result = breakpoints(path);
    const applied = result.items.find(b=>b.line===line);
    if (state==="removed" ? applied : applied?.enabled !== (state==="enabled")) fail("not_applied","Breakpoint change failed");
    return result;
  }),
  "debug.flush":command("debug",{path:"string"},async(_,{path})=>{
    await flushBreakpoints();
    return breakpoints(path);
  }),
  "debug.select":command("debug",{...sessionArg,thread:"integer?",frame:"integer?"},async(ctx,{session,thread,frame})=>{
    sessionAt(session);
    if(thread!==undefined){
      paused(session);
      const threads=await call(commands.debugThreads(session));
      if (!threads.some(t=>t.id===thread)) fail("no_target","Unknown thread");
      check(ctx,"debug");
      await selectThread(session,thread);
      if (sessionAt(session).selectedThread!==thread) fail("not_applied","Thread changed");
    }
    if(frame!==undefined){
      if (!paused(session).s.frames.some(f=>f.id===frame)) fail("no_target","Frame is not on the selected stack");
      selectFrame(session,frame,false);
      if (sessionAt(session).selectedFrame!==frame) fail("not_applied","Frame changed");
    }
    selectSession(session);
    return summary(sessionAt(session));
  }),
  "debug.source":command("debug",{...sessionArg,path:"string",frame:"integer?"},async(ctx,{session,path,frame})=>{
    const current=paused(session).s;
    const target=frame===undefined ? current.frames[0] : current.frames.find(f=>f.id===frame);
    if (!target || target.path!==path) fail("no_target","Selected frame is not in this project file");
    selectSession(session);
    selectFrame(session,target.id,false);
    const result=await reveal(ctx,path,{line:target.line+1,column:target.column+1});
    if(paused(session).s.stops!==current.stops) fail("target_changed","Debug location changed");
    return {session,frame:target.id,...result};
  }),
  "debug.pinTab":command("debug",{...sessionArg,pinned:"boolean"},(_,{session,pinned})=>{
    sessionAt(session);
    pinSession(session,pinned);
    if(!!sessionAt(session).pinned!==pinned) fail("not_applied","Pin was not set");
    return summary(sessionAt(session));
  }),
  "debug.close":command("debug",{session:"integer?",mode:"string"},async(ctx,{session,mode})=>{
    if(!["one","others","all"].includes(mode) || (mode!=="all" && !sessions().some(t=>t.id===session))) fail("invalid_arguments","Choose one, others or all and identify the session");
    const targets=sessions().filter(t=>mode==="one" ? t.id===session : !t.pinned && (mode==="all" || session!==t.id));
    if(!targets.length) fail("no_target","No tab to close");
    if(targets.some(t=>t.status!=="terminated" || t.parent!=null || sessions().some(s=>s.parent===t.id))) fail("confirmation_required","Only ended, independent sessions may be closed");
    for(const t of targets){
      check(ctx,"debug");
      if(sessionAt(t.id)!==t || !await closeSessionTab(t.id) || useDebug.getState().sessions[t.id]) fail("target_changed","Debug session changed");
    }
    return {closed:targets.map(t=>t.id)};
  }),
  "debug.start": command("debug",{...javaTarget,test:"boolean?",waitForStop:"boolean?"},async(ctx,p)=>{
    check(ctx,"run");
    const config = await configFor(ctx,p,p.test ?? false);
    if (sessions().some(s=>s.runConfig?.id===config.id && s.status!=="terminated")) fail("busy","Configuration is already debugging");
    // Wait briefly if a delegated Gradle/Maven wrapper is still finishing teardown after JVM exit,
    // preventing stopRunningInstances from blocking on a modal confirmRerun dialog over CLI.
    const liveRun = () => useRun.getState().sessions.some(s=>s.config.id===config.id && isRunLive(s));
    if (liveRun()) {
      const waitDeadline = Math.min(ctx.deadlineMs, Date.now() + 8000);
      const waitCtl = new AbortController();
      const onAbort = () => waitCtl.abort();
      ctx.signal.addEventListener("abort", onAbort, { once: true });
      const timer = setTimeout(() => waitCtl.abort(), Math.max(0, waitDeadline - Date.now()));
      try {
        await until({ ...ctx, deadlineMs: waitDeadline, signal: waitCtl.signal }, useRun.subscribe, () => liveRun() ? undefined : true);
      } catch {
        check(ctx, "debug");
        if (liveRun()) fail("busy", "Configuration is already running");
      } finally {
        clearTimeout(timer);
        ctx.signal.removeEventListener("abort", onAbort);
      }
    }
    const previous = new Set(sessions().map(s=>s.id));
    await flushBreakpoints();
    check(ctx,"debug");
    await executeActionOrThrow("run.debugConfig",{config,show:false});
    const session = await until(ctx,useDebug.subscribe,()=>sessions().find(s=>!previous.has(s.id) && s.runConfig?.id===config.id && s.id>=0 && s.status!=="starting"));
    const result = p.waitForStop ? await waitStop(ctx,session.id) : summary(session);
    if (result.status==="terminated" && (p.waitForStop || result.exitCode!==0)) fail("debug_failed","The JVM terminated before the requested state",result);
    return result;
  }),
  "debug.wait": command("debug",{...sessionArg,after:"integer?"},(ctx,p)=>waitStop(ctx,p.session,p.after)),
  "debug.threads": command("debug",sessionArg,(_,{session})=>call(commands.debugThreads(sessionAt(session).id))),
  "debug.stack": command("debug",{...sessionArg,thread:"integer?"},async(_,{session,thread})=>{
    const stopped = paused(session);
    const frames = await call(commands.debugStackTrace(session,thread ?? stopped.thread));
    return frames.map(f=>({id:f.id,name:f.name,path:f.path,line:f.line+1,column:f.column+1,module:f.module}));
  }),
  "debug.scopes": command("debug",{...sessionArg,frame:"integer?"},(_,{session,frame})=>{
    const stopped = paused(session);
    const id = frame ?? stopped.s.frames[0]?.id;
    if (id===undefined) fail("not_ready","No frame selected");
    return call(commands.debugScopes(session,id));
  }),
  "debug.variables": command("debug",{...sessionArg,reference:"positive",...pagination},async(_,{session,reference,offset,limit})=>{
    paused(session);
    const list = page(await call(commands.debugVariables(session,reference)),offset,limit);
    return {...list,items:list.items.map(v=>{
      const secret = /password|passwd|credential|token|secret|authorization|cookie|private.?key|api.?key|env(ironment)?\b/i.test(v.name);
      const scalar = /^(?:boolean|byte|short|char|int|long|float|double|java\.lang\.(?:Number|Boolean|Integer|Long|Double))$/i.test(v.typeName ?? "");
      return {name:v.name,type:v.typeName,value:!secret && scalar ? v.value : null,reference:secret ? 0 : v.variablesReference};
    })};
  }),
  "debug.step": command("debug",{...sessionArg,kind:"string"},async(ctx,{session,kind})=>{
    if (kind!=="over" && kind!=="into" && kind!=="out") fail("invalid_arguments","kind: over, into or out");
    const {s,thread} = paused(session);
    await resumeExecution(session,()=>call(commands.debugStep(session,thread,kind)));
    return waitStop(ctx,session,s.stops);
  }),
  "debug.continue": command("debug",{...sessionArg,waitForStop:"boolean?"},async(ctx,{session,waitForStop})=>{
    const {s,thread} = paused(session);
    await resumeExecution(session,()=>call(commands.debugResume(session,thread)));
    return waitForStop ? waitStop(ctx,session,s.stops) : summary(sessionAt(session));
  }),
  "debug.pause": command("debug",{...sessionArg,thread:"integer"},async(ctx,{session,thread})=>{
    const prior = sessionAt(session);
    if(prior.status !== "running") fail("unavailable","Session is not running");
    await call(commands.debugPause(session,thread));
    return waitStop(ctx,session,prior.stops);
  }),
  "debug.stop": command("debug",sessionArg,async(ctx,{session})=>{
    sessionAt(session);
    await stopSession(session);
    return until(ctx,useDebug.subscribe,()=>{
      const current = useDebug.getState().sessions[session];
      return !current || current.status==="terminated" ? {session,status:"terminated"} : undefined;
    });
  }),
};
