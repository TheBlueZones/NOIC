import { activeSuite, setCoverageVisible, useCoverage } from "@/features/coverage/store";
import { refreshEndpoints, useEndpoints } from "@/features/http-client/endpointsWindow/store";
import { refreshMetrics, usePerf } from "@/features/perf/store";
import { scanProject, useTodos } from "@/features/todo/store";
import { useTodoView } from "@/features/todo/TodoView";
import { call, commands } from "@/platform/ipc";
import { executeActionOrThrow } from "@/platform/actions";
import {isDistractionFree,toggleDistractionFree} from "@/workbench/distractionFree";
import { focusEditor } from "@/workbench/focus";
import { reorderedTabs } from "@/platform/windowGroups";
import { PROJECT_COLOR_COUNT } from "@/workbench/projectColor";
import { setTabColorOverride, tabColorOverride } from "@/workbench/tabColors";
import { INDEX_TASK_ID, useTasks } from "@/workbench/tasks";
import { closeSelectedContent } from "@/workbench/toolwindows/content";
import { deleteLayout,layoutNames,layoutsPersisted,renameLayout,saveLayout,useToolWindowLayouts } from "@/workbench/toolwindows/layouts";
import { hideToolWindow, jumpToLastToolWindow, toolWindowLayoutSnapshot, useToolWindowLayout } from "@/workbench/toolwindows/store";
import { editorState } from "./editor";
import { check,command, fail, type Context } from "./protocol";
import { displayPanel } from "./window";

const readGroup=()=>call(commands.windowGroupCurrent());
function groupState(tabs:Awaited<ReturnType<typeof readGroup>>){
  return {
    name:tabs[0]?.groupName??null,
    selected:tabs.find(t=>t.selected)?.label??null,
    tabs:tabs.map(t=>({window:t.label,project:t.remoteHost?null:t.root,selected:!!t.selected,current:t.current,dormant:!!t.dormant,color:t.root&&!t.remoteHost?tabColorOverride(t.root):null})),
  };
}
async function localTabs(ctx:Context){
  const tabs=await readGroup();
  check(ctx,"trusted");
  if(tabs.length<2 || !tabs.some(t=>t.current && t.label===ctx.window)) fail("no_target","Select a grouped project window");
  if(tabs.some(t=>t.remoteHost || !t.root)) fail("forbidden","Only local project groups are supported");
  return tabs;
}
async function switchTab(ctx:Context,target:string|number) {
  const tabs=await localTabs(ctx);
  const to=typeof target==="string" ? tabs.find(t=>t.label===target) : tabs[(tabs.findIndex(t=>t.current)+target+tabs.length)%tabs.length];
  if(!to) fail("no_target","Choose a window from window.tabs");
  if(to.dormant) fail("unavailable","Wake the hibernated window first");
  await call(commands.windowGroupSelect(to.label));
  const state=groupState(await readGroup());
  if(state.selected!==to.label) fail("not_applied","The native window group did not switch");
  return state;
}
function layoutList(){
  return {names:layoutNames(),active:useToolWindowLayouts.getState().active,layout:toolWindowLayoutSnapshot()};
}
function verifiedLayout(name:string|null){
  const result=layoutList();
  if(result.active!==name || !layoutsPersisted()) fail("not_applied","Layout was not persisted");
  return result;
}
function availableName(raw:string){
  const name=raw.trim();
  if(name.length>80 || /[\x00-\x1f\x7f]/.test(name)) fail("invalid_arguments","Use a layout name of 1–80 characters");
  if(layoutNames().includes(name)) fail("conflict","A layout with that name exists");
  return name;
}
function requireLayout(name:string){
  if(!layoutNames().includes(name)) fail("no_target","Choose an existing layout from layout.list");
}
function restore(kind:"restoreDefault"|"restoreCurrent"){
  return command("trusted",{},async()=>{
    const expected=kind==="restoreDefault" ? null : useToolWindowLayouts.getState().active;
    await executeActionOrThrow("layout."+kind);
    return verifiedLayout(expected);
  });
}
export const workspaceCommands={
  "editor.toggleZen":command("trusted",{},()=>{
    const before=isDistractionFree();
    toggleDistractionFree();
    if(isDistractionFree()===before) fail("not_applied","Distraction Free mode did not change");
    return {distractionFree:isDistractionFree(),...layoutList()};
  }),
  "window.new":command("window",{},async ctx=>({window:await call(commands.workbenchNew(Math.max(1,ctx.deadlineMs-Date.now()))),ready:true})),
  "window.next":command("window",{},async()=>({window:await call(commands.workbenchCycle(true))})),
  "window.previous":command("window",{},async()=>({window:await call(commands.workbenchCycle(false))})),
  "window.tabs":command("window",{},async()=>groupState(await readGroup())),
  "window.selectTab":command("trusted",{tab:"string"},(ctx,{tab})=>switchTab(ctx,tab)),
  "window.nextTab":command("trusted",{},ctx=>switchTab(ctx,1)),
  "window.previousTab":command("trusted",{},ctx=>switchTab(ctx,-1)),
  "window.reorderTabs":command("trusted",{tab:"string",target:"string"},async(ctx,p)=>{
    const tabs=await localTabs(ctx);
    if(![p.tab,p.target].every(label=>tabs.some(t=>t.label===label))) fail("no_target","Choose two tabs in this group");
    const order=reorderedTabs(tabs,p.tab,p.target);
    await call(commands.windowGroupReorder(order));
    const result=groupState(await readGroup());
    if(result.tabs.length!==order.length || result.tabs.some((t,i)=>t.window!==order[i])) fail("not_applied","Tab order changed");
    return result;
  }),
  "window.setTabColor":command("trusted",{color:"string"},async(ctx,p)=>{
    const tabs=await localTabs(ctx);
    const root=tabs.find(t=>t.current)!.root!;
    const color=p.color==="auto" ? null : p.color.toLowerCase();
    if(color!==null && !/^#[a-f0-9]{6}$/.test(color) && !(/^[1-9]$/.test(color) && Number(color)<=PROJECT_COLOR_COUNT)) fail("invalid_arguments","Use a #rrggbb, 1–9, or auto");
    const previous=tabColorOverride(root);
    setTabColorOverride(root,color);
    if(tabColorOverride(root)!==color) fail("not_applied","Color not persisted");
    return {previous,color,tab:ctx.window};
  }),
  "layout.list":command("window",{},layoutList),
  "layout.save":command("trusted",{name:"string"},(_,{name})=>{
    const n=availableName(name);
    saveLayout(n);
    return verifiedLayout(n);
  }),
  "layout.saveCurrent":command("layout",{name:"string"},async(_,{name})=>{
    requireLayout(name);
    if(useToolWindowLayouts.getState().active!==name) fail("conflict","The named layout is not active");
    await executeActionOrThrow("layout.saveCurrent",name);
    return verifiedLayout(name);
  }),
  "layout.restore":command("trusted",{name:"string"},async(_,{name})=>{
    requireLayout(name);
    await executeActionOrThrow("layout.restore",name);
    return verifiedLayout(name);
  }),
  "layout.restoreCurrent":restore("restoreCurrent"),
  "layout.restoreDefault":restore("restoreDefault"),
  "layout.rename":command("layout",{name:"string",newName:"string"},(_,{name,newName})=>{
    requireLayout(name);
    const n=availableName(newName);
    const active=useToolWindowLayouts.getState().active;
    if(!renameLayout(name,n) || !layoutNames().includes(n)) fail("not_applied","Layout was not renamed");
    return verifiedLayout(active===name ? n : active);
  }),
  "layout.delete":command("layout",{name:"string"},(_,{name})=>{
    requireLayout(name);
    const active=useToolWindowLayouts.getState().active;
    deleteLayout(name);
    if(layoutNames().includes(name)) fail("not_applied","Layout was not removed");
    return verifiedLayout(active===name ? null : active);
  }),
  "toolwindow.focusEditor":command("window",{},()=>{
    focusEditor();
    return editorState();
  }),
  "toolwindow.jumpToLast":command("window",{},()=>{
    const before=JSON.stringify(toolWindowLayoutSnapshot());
    jumpToLastToolWindow();
    const after=toolWindowLayoutSnapshot();
    if(JSON.stringify(after)===before && !useToolWindowLayout.getState().lastActive) fail("no_target","No previous tool window");
    return {focused:useToolWindowLayout.getState().focused,lastActive:useToolWindowLayout.getState().lastActive,layout:after};
  }),
  "toolwindow.closeContent":command("window",{},()=>{
    const s=useToolWindowLayout.getState();
    const id=s.focused ?? s.lastActive;
    if(!id) fail("no_target","No active tool window");
    const closedTab=closeSelectedContent(id);
    if(!closedTab) hideToolWindow(id);
    return {panel:id,closedTab,layout:toolWindowLayoutSnapshot()};
  }),
  "workbench.pauseIndexing":command("project",{},async()=>{
    const scan=useTasks.getState().tasks.find(t=>t.id===INDEX_TASK_ID && !t.done)?.scan;
    if(!scan || scan.paused) fail("unavailable","No running indexing scan to pause");
    await call(commands.indexSetPaused(scan.id,true));
    return {scanId:scan.id,paused:true};
  }),
  "workbench.resumeIndexing":command("project",{},async()=>{
    const scan=useTasks.getState().tasks.find(t=>t.id===INDEX_TASK_ID && !t.done)?.scan;
    if(!scan || !scan.paused) fail("unavailable","No paused indexing scan to resume");
    await call(commands.indexSetPaused(scan.id,false));
    return {scanId:scan.id,paused:false};
  }),
  "perf.showMemory":command("window",{},async()=>{
    const rttMs=await refreshMetrics();
    const metrics=usePerf.getState().metrics;
    if(!metrics) fail("unavailable","Performance metrics are unavailable");
    return {rttMs,metrics};
  }),
  "todo.refresh":command("trusted",{},async()=>{
    await scanProject();
    const {scanned,live,limitHit,error}=useTodos.getState();
    if(error) fail("not_applied",error);
    let total=0;
    for(const list of scanned.values()) total+=list.length;
    return {files:scanned.size,liveFiles:live.size,total,limitHit};
  }),
  "todo.showCurrentFile":command("trusted",{},ctx=>{
    useTodoView.getState().setTab("file");
    const panel=displayPanel(ctx,"todo",true);
    return {tab:useTodoView.getState().tab,panel};
  }),
  "endpoints.refresh":command("trusted",{},async()=>{
    await refreshEndpoints();
    const {endpoints,loaded,error}=useEndpoints.getState();
    if(error) fail("not_applied",error);
    return {loaded,total:endpoints.length,items:endpoints.slice(0,100).map(e=>({id:e.id,method:e.method,path:e.path,target:e.target,file:e.file,line:e.line+1}))};
  }),
  "coverage.show":command("trusted",{},ctx=>{
    const suite=activeSuite();
    if(!suite) fail("unavailable","No coverage suite is loaded");
    setCoverageVisible(true);
    displayPanel(ctx,"coverage",true);
    if(!useCoverage.getState().visible) fail("not_applied","Coverage did not become visible");
    return {suite:suite.name,visible:true};
  }),
  "coverage.hide":command("trusted",{},()=>{
    if(!useCoverage.getState().visible) fail("unavailable","Coverage is not currently shown");
    setCoverageVisible(false);
    if(useCoverage.getState().visible) fail("not_applied","Coverage remained visible");
    return {visible:false};
  }),
};
