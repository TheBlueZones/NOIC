import { afterEach, describe, expect, it, vi } from "vitest";
import { useProject } from "@/platform/project";
import { check, command, page, until, type Context } from "./protocol";

const initial=useProject.getState();
function fresh() {
  const controller=new AbortController();
  const ctx:Context={id:1,window:"main",project:"/fixture",trusted:true,grants:[],method:"editor.test",params:{},signal:controller.signal,deadlineMs:Date.now()+30_000};
  useProject.setState({project:{root:"/fixture",trusted:true} as NonNullable<typeof initial.project>,opening:false,openingPath:null});
  return {ctx,controller};
}
afterEach(()=>useProject.setState(initial,true));

describe("owner grants and target isolation",()=>{
  it("rejects missing grants, extra keys and invalid positions without starting the action",async()=>{
    const {ctx}=fresh();
    const run=vi.fn();
    const action=command("edit",{line:"positive",column:"positive?"},run);
    await expect(action.run({...ctx,params:{line:1}})).rejects.toMatchObject({code:"confirmation_required"});
    ctx.grants.push("edit");
    for(const params of [{line:0},{line:1,command:"anything"},{line:2.2},{line:1,column:0},{line:1,column:null}])
      await expect(action.run({...ctx,params})).rejects.toMatchObject({code:"invalid_arguments"});
    expect(run).not.toHaveBeenCalled();
    expect(()=>check({...ctx,trusted:false},"edit")).toThrow(/trusted/);
    expect(()=>check({...ctx,project:"/elsewhere"},"edit")).toThrow(/changed/);
  });
  it("does not issue a completed receipt when the target changes in flight",async()=>{
    const {ctx}=fresh();
    const operation=command("trusted",{},async()=>{useProject.setState({project:null});return 10;});
    await expect(operation.run(ctx)).rejects.toMatchObject({code:"target_changed"});
  });
  it("releases subscriptions on abort and after synchronous completion",async()=>{
    const {ctx,controller}=fresh();
    const off=vi.fn();
    const pending=until(ctx,()=>off,()=>undefined);
    controller.abort();
    await expect(pending).rejects.toMatchObject({code:"timeout"});
    expect(off).toHaveBeenCalledOnce();
    let done=false;
    await expect(until(fresh().ctx,()=>{done=true;return off;},()=>done?"finished":undefined)).resolves.toBe("finished");
    expect(off).toHaveBeenCalledTimes(2);
  });
  it("pages without duplicating the last row and rejects an unbounded result",()=>{
    const rows=[1,2,3];
    const first=page(rows,0,2);
    expect(page(rows,first.next!,2)).toEqual({total:3,offset:2,items:[3],next:null});
    expect(()=>page(rows,0,501)).toThrow(/limit/);
  });
});
