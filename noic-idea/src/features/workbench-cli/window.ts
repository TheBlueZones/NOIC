import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useContributions } from "@/workbench/contributions";
import { toolWindowApplies, useToolWindowAvailability } from "@/workbench/toolwindows/availability";
import { useToolWindowLayout, SLOTS, openInActionId, resizeDelta, setToolWindowOpenIn, setToolWindowSize, setToolWindowViewMode, slotAnchor, hideToolWindow, isDetachedMode, isToolWindowVisible, moveToolWindow, showToolWindow, slotOfId, toggleMaximizeToolWindow, toolWindowLayoutSnapshot, viewModeOf, type ToolWindowSlot } from "@/workbench/toolwindows/store";
import { editorState } from "./editor";
import { call, commands } from "@/platform/ipc";
import { check, command, fail, rendered, type Context } from "./protocol";

const slots = new Set<ToolWindowSlot>(["left","right","bottom","left-split","right-split","bottom-split"]);
export function panelInfo(id:string,ctx:Context) {
  const tw = useContributions.getState().toolWindows.get(id);
  if (!tw) fail("unknown_action","No such tool window");
  const applicable = (tw.requiresProject === false || !!ctx.project) && toolWindowApplies(tw,useToolWindowAvailability.getState().unavailable);
  const mode = viewModeOf(id);
  const available = applicable && !isDetachedMode(mode) && !tw.verbatim;
  const state=useToolWindowLayout.getState(),slot=slotOfId(id);
  return {panel:id, title:tw.title, mode, slot, openIn:state.placements[id]?.openIn ?? "button", size:slot && state.sizes[slotAnchor(slot)], visible:isToolWindowVisible(id), available};
}
function panel(ctx:Context,id:string) {
  const info=panelInfo(id,ctx);
  if (!info.available) fail("unavailable","Panel is detached, external or unavailable in this project");
  if (/terminal|console|agent|service|docker|remote|database/i.test(id)) check(ctx,"run");
  return info;
}
export function displayPanel(ctx:Context,id:string,open?:boolean) {
  const before=panel(ctx,id);
  const visible=open ?? !before.visible;
  if (before.visible!==visible) {
    if (visible) showToolWindow(id,false);
    else hideToolWindow(id);
  }
  const result = panelInfo(id,ctx);
  if (result.visible!==visible) fail("not_applied","Panel visibility did not change");
  return result;
}
const panelArg={panel:"string"} as const;
export const windowCommands = {
  "window.resize": command("window",{width:"positive",height:"positive"},async(ctx,p)=>{
    if (p.width<480 || p.height<320 || p.width>32768 || p.height>32768) fail("invalid_arguments","Expected a logical size between 480×320 and 32768×32768");
    const [width,height]=await call(commands.workbenchResize(p.width,p.height));
    return rendered(ctx,()=>Math.abs(window.innerWidth-width)<=2 && Math.abs(window.innerHeight-height)<=2
      ? {window:ctx.window,width,height,clamped:width!==p.width || height!==p.height,focused:document.hasFocus()} : undefined);
  }),
  "window.state": command("window",{},async ctx=>{
    const current = getCurrentWebviewWindow();
    const [size,scale] = await Promise.all([current.innerSize(),current.scaleFactor()]);
    return {window:ctx.window,project:ctx.project,background:document.visibilityState,focused:document.hasFocus(),width:size.width,height:size.height,scale,
      ...editorState(),layout:toolWindowLayoutSnapshot()};
  }),
  "panel.list": command("window",{},ctx=>[...useContributions.getState().toolWindows.keys()].map(id=>panelInfo(id,ctx))),
  "panel.show": command("window",panelArg,(ctx,p)=>displayPanel(ctx,p.panel,true)),
  "panel.hide": command("window",panelArg,(ctx,p)=>displayPanel(ctx,p.panel,false)),
  "panel.toggle": command("window",panelArg,(ctx,p)=>displayPanel(ctx,p.panel)),
  "panel.move": command("window",{...panelArg,slot:"string"},(ctx,p)=>{
    panel(ctx,p.panel);
    if (!slots.has(p.slot as ToolWindowSlot)) fail("invalid_arguments","slot: left, right, bottom or one of their -split slots");
    moveToolWindow(p.panel,p.slot as ToolWindowSlot);
    if(slotOfId(p.panel)!==p.slot) fail("not_applied","Panel placement did not change");
    return panelInfo(p.panel,ctx);
  }),
  "panel.openIn":command("window",{...panelArg,slot:"string"},(ctx,p)=>{
    panel(ctx,p.panel);
    const slot=SLOTS.find(s=>s===p.slot || openInActionId(s)===p.slot);
    if (!slot && p.slot!=="button") fail("invalid_arguments","Use a valid panel position or button");
    setToolWindowOpenIn(p.panel,slot ?? null);
    const result=panelInfo(p.panel,ctx);
    if (result.openIn!==(slot ?? "button")) fail("not_applied","Placement did not change");
    return result;
  }),
  "panel.mode":command("window",{...panelArg,mode:"string"},(ctx,p)=>{
    panel(ctx,p.panel);
    if (p.mode!=="dockPinned" && p.mode!=="dockUnpinned" && p.mode!=="undock") fail("invalid_arguments","Use dockPinned, dockUnpinned or undock (native detached windows require interaction)");
    setToolWindowViewMode(p.panel,p.mode);
    const result=panelInfo(p.panel,ctx);
    if (result.mode!==p.mode) fail("not_applied","Panel mode did not change");
    return result;
  }),
  "panel.resize":command("window",{...panelArg,direction:"string?",size:"positive?"},(ctx,p)=>{
    const {slot,visible,size}=panel(ctx,p.panel);
    if (!slot || !visible || !size) fail("unavailable","Panel is hidden");
    const anchor=slotAnchor(slot);
    const dir=p.direction;
    if ((dir!==undefined)===(p.size!==undefined) || (dir!==undefined && dir!=="left" && dir!=="right" && dir!=="up" && dir!=="down")) fail("invalid_arguments","Use size or a direction (left, right, up or down)");
    const next=p.size ?? size+resizeDelta(anchor,dir!);
    if (next<80 || next>(anchor==="bottom" ? window.innerHeight : window.innerWidth)-100 || (dir && next===size)) fail("invalid_arguments","Invalid size or direction for the selected dock");
    setToolWindowSize(anchor,next);
    const result=panelInfo(p.panel,ctx);
    if (result.size!==next) fail("not_applied","Panel size did not change");
    return result;
  }),
  "panel.maximize": command("window",panelArg,(ctx,p)=>{
    const before = panel(ctx,p.panel);
    if (!before.visible) fail("unavailable","Panel is hidden");
    const previous=!!toolWindowLayoutSnapshot().maximizedWindows?.[p.panel];
    toggleMaximizeToolWindow(p.panel);
    const maximized=!!toolWindowLayoutSnapshot().maximizedWindows?.[p.panel];
    if(previous===maximized) fail("not_applied","Panel did not change");
    return {...panelInfo(p.panel,ctx),maximized};
  }),
};
