import { redo, selectAll, undo } from "@codemirror/commands";
import {editorController} from "@/editor/core/controller";
import {setLineSeparators, setFileWritable} from "@/editor/core/fileAttributes";
import {diagnosticsAt,gotoDiagnostic} from "@/editor/lsp/diagnostics";
import {methodStop} from "@/editor/navigation/structureNav";
import {call,commands} from "@/platform/ipc";
import { EditorView } from "@codemirror/view";
import { activeEditor, documentSynced, editorsFor, offsetToPos, type TextEditorHandle } from "@/editor/api";
import { executeActionOrThrow } from "@/platform/actions";
import { editorService, maybeEditorService } from "@/workbench/contributions";
import { goToOccurrence } from "@/workbench/toolwindows/actions";
import { check, command, fail, rendered, type Context } from "./protocol";

const shown = (h: TextEditorHandle) => h.view.dom.isConnected && h.view.scrollDOM.clientWidth > 0 && h.view.scrollDOM.clientHeight > 0;
export function visibleEditor(): TextEditorHandle | null {
  const path = maybeEditorService()?.activePath();
  if (!path) return null;
  const active = activeEditor();
  if (active?.ctx.path === path && shown(active)) return active;
  return editorsFor(path).find(shown) ?? null;
}

const coordinate = (h: TextEditorHandle, pos: number) => {
  const {line,col} = offsetToPos(h.view.state.doc,pos);
  return {line:line+1,column:col+1};
};
export function editorState() {
  const service = maybeEditorService();
  const handle = visibleEditor();
  const tabs = service?.openTabs?.() ?? [];
  if (!handle) return {editor:null, tabs:tabs.length, kind:service?.activeInput?.()?.kind ?? null};
  const {ctx, view} = handle;
  const {main} = view.state.selection;
  const {doc} = view.state;
  return {
    tabs:tabs.length, kind:service?.activeInput?.()?.kind ?? null,
    editor:{path:ctx.path, language:ctx.language, readOnly:ctx.readOnly || view.state.readOnly,
      ...coordinate(handle,main.head), selection:{start:coordinate(handle,main.from),end:coordinate(handle,main.to)},
      dirty:service?.dirtyDocumentIds?.().includes(ctx.doc) ?? false, lines:doc.lines,
      visible:{from:doc.lineAt(view.viewport.from).number,to:doc.lineAt(view.viewport.to).number},
    },
  };
}

/** CLI coordinates are one-based, columns count UTF-16 units like the LSP bridge. */
export function offset(h: TextEditorHandle, line: number, column: number) {
  const {doc} = h.view.state;
  if (line < 1 || line > doc.lines) fail("invalid_arguments", "Line is outside this document");
  const row = doc.line(line);
  if (column < 1 || column > row.length + 1) fail("invalid_arguments", "Column is outside this line");
  return row.from + column-1;
}

export async function editorFor(ctx: Context, path: string) {
  check(ctx,"trusted");
  if (visibleEditor()?.ctx.path !== path) {
    await editorService().openFile(path, { focus:false, preview:false });
    check(ctx,"trusted");
    if (editorService().activePath() !== path) fail("no_editor", "The requested text editor did not open");
  }
  const handle = await rendered(ctx,() => {
    const current = visibleEditor();
    return current?.ctx.path === path ? current : undefined;
  });
  await handle.view.state.facet(documentSynced)?.();
  check(ctx,"trusted");
  if (handle !== visibleEditor()) fail("target_changed", "Editor changed during the request");
  return handle;
}

export const point = { path:"string",line:"positive",column:"positive?" } as const;
const span = { ...point, endLine:"positive?",endColumn:"positive?" } as const;
interface Selection {line:number; column?:number; endLine?:number; endColumn?:number}
export function bounds(editor:TextEditorHandle,p:Selection) {
  if ((p.endLine === undefined) !== (p.endColumn === undefined)) fail("invalid_arguments", "Use endLine and endColumn together");
  const from = offset(editor,p.line,p.column ?? 1);
  const to = p.endLine === undefined ? from : offset(editor,p.endLine,p.endColumn!);
  if (to < from) fail("invalid_arguments","The end precedes the start");
  return {from,to};
}
export async function reveal(ctx:Context,path:string,p:Selection) {
  const h = await editorFor(ctx,path);
  const {from,to} = bounds(h,p);
  h.view.dispatch({ selection:{anchor:from,head:to}, effects:EditorView.scrollIntoView(from,{y:"center"}) });
  return rendered(ctx,()=>{
    if (h !== visibleEditor()) fail("target_changed","Active editor changed");
    const {main} = h.view.state.selection;
    const rect = h.view.coordsAtPos(from);
    const viewport = h.view.scrollDOM.getBoundingClientRect();
    if (main.anchor !== from || main.head !== to || !rect || rect.bottom <= viewport.top || rect.top >= viewport.bottom) return;
    return {...editorState(), revealed:true, targetLine:p.line};
  });
}


async function localModel(ctx:Context,path:string){
  const h=await editorFor(ctx,path);
  const model=editorController().manager.get(path);
  if(!model || model.virtual || model.getMeta().doc!==h.ctx.doc) fail("unavailable","Select a local document");
  return {h,model};
}
function nextMethod(direction:1|-1) {
  return command("trusted",{...point,line:"positive?"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    const before=h.view.state.doc;
    const from=p.line===undefined?h.view.state.selection.main.head:offset(h,p.line,p.column??1);
    const outline=await call(commands.docOutline(h.ctx.doc));
    if(before!==h.view.state.doc || visibleEditor()!==h) fail("target_changed","Document changed during outline retrieval");
    const pos=methodStop(outline,offsetToPos(before,from),direction);
    if(!pos) fail("no_target","No method in this direction");
    return reveal(ctx,p.path,{line:pos.line+1,column:pos.col+1});
  });
}
function highlighted(direction:1|-1|0){
  return command("trusted",{...point,line:"positive?"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    if(p.line) h.view.dispatch({selection:{anchor:offset(h,p.line,p.column??1)}});
    if(direction && !gotoDiagnostic(h.view,direction)) fail("no_target","No diagnostics in this document");
    const problems=diagnosticsAt(h.view,h.view.state.selection.main.head);
    if(!problems.length) fail("no_target","No diagnostic at this location");
    return {...editorState(),diagnostics:problems.map(({diagnostic:d})=>({severity:d.severity,message:d.message,source:d.source}))};
  });
}
function historyEdit(kind:"undo"|"redo"){
  return command("edit",{path:"string"},async(ctx,{path})=>{
    const h=await editorFor(ctx,path);
    if(h.ctx.readOnly || h.view.state.readOnly || h.ctx.virtual) fail("forbidden","Read-only document");
    const before=h.view.state.doc;
    const ran=kind==="undo" ? undo(h.view) : redo(h.view);
    await h.view.state.facet(documentSynced)?.();
    if(visibleEditor()!==h) fail("target_changed","Editor changed");
    if(!ran || before.eq(h.view.state.doc)) fail("unavailable",`Nothing to ${kind}`);
    return {...editorState(),changed:true};
  });
}
function navHistory(op:"back"|"forward"|"lastEditLocation"|"nextEditLocation"){
  return command("trusted",{},async()=>{
    const before=JSON.stringify(editorState().editor);
    const ctrl=editorController();
    await ctrl[op]();
    const after=editorState();
    if(JSON.stringify(after.editor)===before) fail("no_target","No navigation location available");
    return {...after,moved:true};
  });
}
function occurrence(dir:1|-1){
  return command("trusted",{},()=>{
    const before=JSON.stringify(editorState().editor);
    if(!goToOccurrence(dir)) fail("no_target","No occurrence available in tool windows");
    const after=editorState();
    return {...after,moved:JSON.stringify(after.editor)!==before};
  });
}
const moreEditorCommands={
  "edit.undo":historyEdit("undo"),
  "edit.redo":historyEdit("redo"),
  "edit.selectAll":command("trusted",{path:"string"},async(ctx,{path})=>{
    const h=await editorFor(ctx,path);
    selectAll(h.view);
    const {main}=h.view.state.selection;
    if(main.from!==0 || main.to!==h.view.state.doc.length) fail("not_applied","Selection did not cover the document");
    return {...editorState(),length:h.view.state.doc.length};
  }),
  "navigate.back":navHistory("back"),
  "navigate.forward":navHistory("forward"),
  "navigate.lastEditLocation":navHistory("lastEditLocation"),
  "navigate.nextEditLocation":navHistory("nextEditLocation"),
  "navigate.nextOccurrence":occurrence(1),
  "navigate.prevOccurrence":occurrence(-1),
  "navigate.nextMethod":nextMethod(1),
  "navigate.previousMethod":nextMethod(-1),
  "navigate.nextError":highlighted(1),
  "navigate.prevError":highlighted(-1),
  "code.showErrorDescription":highlighted(0),
  "editor.reopenClosedTab":command("trusted",{},async()=>{
    const before=maybeEditorService()?.openPaths?.()??[];
    await editorController().reopenClosed();
    const after=maybeEditorService()?.openPaths?.()??[];
    if(after.length<=before.length && after.every((p,i)=>p===before[i])) fail("no_target","No recently closed tab to reopen");
    return {...editorState(),reopened:true};
  }),
  "file.toggleReadOnly":command("edit",{path:"string",readOnly:"boolean?"},async(ctx,{path,readOnly})=>{
    const {model}=await localModel(ctx,path);
    const previous=model.getMeta().readOnly;
    const target=readOnly??!previous;
    if(target!==previous) await setFileWritable(model,!target);
    const current=model.getMeta().readOnly;
    if(current!==target) fail("not_applied","Read-only attribute did not change");
    return {path,previous,readOnly:current};
  }),
  "file.reloadAllFromDisk":command("edit",{},async ctx=>{
    const service=editorService();
    if((service.dirtyDocumentIds?.().length ?? 0) || service.dirtyCustomDocumentCount?.())
      fail("confirmation_required","Save pending edits before reloading all open documents");
    const paths=(service.openPaths?.()??[]).filter(p=>p.startsWith(ctx.project+"/") && !/\/\./.test(p.slice(ctx.project!.length)));
    await editorController().reloadFromDisk(paths);
    return {reloaded:paths.length,paths,...editorState()};
  }),
  "editor.attributes":command("trusted",{path:"string"},async(ctx,{path})=>{
    const {model}=await localModel(ctx,path);
    const {encoding,hasBom,lineEnding,readOnly,dirty}=model.getMeta();
    return {path,encoding,hasBom,lineEnding,readOnly,dirty};
  }),
  "editor.eol":command("edit",{path:"string",lineEnding:"string"},async(ctx,{path,lineEnding})=>{
    if(lineEnding!=="cr" && lineEnding!=="lf" && lineEnding!=="crLf") fail("invalid_arguments","Choose cr, lf, or crLf");
    const {h,model}=await localModel(ctx,path);
    if(h.view.state.readOnly || model.getMeta().readOnly) fail("forbidden","Read-only document");
    const previous=model.getMeta().lineEnding;
    await setLineSeparators(model,lineEnding);
    const meta=model.getMeta();
    if(meta.doc!==h.ctx.doc || meta.lineEnding!==lineEnding) fail("not_applied","Line separators were not changed");
    return {path,previous,lineEnding,dirty:meta.dirty};
  }),
  "file.reloadFromDisk":command("edit",{path:"string"},async(ctx,{path})=>{
    const {h,model}=await localModel(ctx,path);
    if(model.getMeta().dirty) fail("confirmation_required","Save pending edits before reloading");
    await editorController().reloadFromDisk([path]);
    const disk=await call(commands.fsReadText(path));
    const meta=model.getMeta();
    if(visibleEditor()!==h || meta.dirty || h.view.state.doc.toString()!==disk.replace(/\r\n?/g,"\n")) fail("not_applied","Editor differs from disk");
    return {...editorState(),encoding:meta.encoding,lineEnding:meta.lineEnding};
  }),
};

export const editorCommands = {
  ...moreEditorCommands,
  "editor.state": command("window",{},editorState),
  "editor.tabs": command("window",{},() => ({ paths:maybeEditorService()?.openPaths?.() ?? [], ...editorState() })),
  "editor.open": command("trusted",{...point,line:"positive?"},(ctx,p)=>reveal(ctx,p.path,{...p,line:p.line ?? 1})),
  "editor.select": command("trusted",span,(ctx,p)=>reveal(ctx,p.path,p)),
  "editor.close": command("trusted",{path:"string"},async (_, {path})=>{
    const service = editorService();
    if (!service.openPaths?.().includes(path) || !service.closePath) fail("unavailable","No such open tab");
    const dirty = service.dirtyDocumentIds?.() ?? [];
    if (dirty.length || service.dirtyCustomDocumentCount?.()) fail("confirmation_required","Resolve pending edits in the IDE before closing tabs");
    if (!(await service.closePath(path)) || service.openPaths?.().includes(path)) fail("not_applied","Tab was not closed");
    return { closed:path, ...editorState() };
  }),
  "editor.replace": command("edit",{...span,expected:"text",text:"text"},async(ctx,p)=>{
    const h = await editorFor(ctx,p.path);
    if (h.ctx.readOnly || h.view.state.readOnly || h.ctx.virtual) fail("forbidden","Read-only document");
    const {from,to} = bounds(h,p);
    if (h.view.state.sliceDoc(from,to) !== p.expected) fail("conflict","Selection changed; no edit applied");
    h.view.dispatch({changes:{from,to,insert:p.text},userEvent:"input"});
    await h.view.state.facet(documentSynced)?.();
    if (visibleEditor() !== h || h.view.state.sliceDoc(from,from+p.text.length) !== p.text) fail("not_applied","Edit could not be verified");
    return { ...editorState(), replaced:to-from, inserted:p.text.length };
  }),
  "editor.save": command("edit",{path:"string"},async(ctx,{path})=>{
    const h = await editorFor(ctx,path);
    const service = editorService();
    if (service.dirtyDocumentIds?.().some(id=>id!==h.ctx.doc) || service.dirtyCustomDocumentCount?.())
      fail("confirmation_required","Save All would include other tabs");
    await executeActionOrThrow("file.save",{skipUntitled:true});
    if (service.dirtyDocumentIds?.().includes(h.ctx.doc)) fail("not_applied","Document is still modified");
    return { ...editorState(), saved:path };
  }),
  "editor.format": command("edit",{path:"string"},async(ctx,{path})=>{
    const h = await editorFor(ctx,path);
    const before = h.view.state.doc;
    if (h.ctx.readOnly || !(await editorService().reformat?.(path))) fail("unavailable","Formatter is unavailable for this file");
    await h.view.state.facet(documentSynced)?.();
    return {...editorState(),changed:!before.eq(h.view.state.doc)};
  }),
};
