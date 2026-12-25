import { CompletionContext } from "@codemirror/autocomplete";
import { smartMatches } from "@/editor/lsp/completion";
import { extractTypeInfo } from "@/editor/lsp/typeInfo";
import { memberAt, methodSignature, superMethods, withdrawnLevelsEmpty } from "@/editor/navigation/structureNav";
import { ChangeSet, Text } from "@codemirror/state";
import { useDocMeta } from "@/editor/core/model/document";
import { offsetsToRange, textEditsToChanges } from "@/editor/lsp/positions";
import { classifyAction } from "@/editor/refactor/catalog";
import { binaryName, enclosingTypes } from "@/features/code-insight/bytecode";
import { ensureSyntaxTree } from "@codemirror/language";
import { mapperAt, mapperDestinations } from "@/features/xml-java/mapper";
import { Channel } from "@tauri-apps/api/core";
import { documentSynced, editorsFor, offsetToPos, type TextEditorHandle } from "@/editor/api";
import { diagnosticsFor, subscribeDiagnostics } from "@/editor/lsp/diagnostics";
import { refreshServers, useServers } from "@/features/code-insight/servers";
import { call, commands, nextRequestId, type Pos, type Range, type WorkspaceEdit, type CodeAction, type References, type Location } from "@/platform/ipc";
import { jvmModuleDir } from "@/platform/javaLaunch";
import { relativePath } from "@/platform/project";
import { isVirtualUri } from "@/platform/virtualDocs";
import { editorService } from "@/workbench/contributions";
import { bounds, editorFor, editorState, offset, point, reveal, visibleEditor } from "./editor";
import { cancellable, check, command, fail, page, pagination, until, type Context } from "./protocol";

const pathArg = {path:"string"} as const;
const location = (p: Pos) => ({line:p.line+1,column:p.col+1});
const range = (r: Range) => ({start:location(r.start),end:location(r.end)});
const target = (l: Location) => ({path:l.path,range:range(l.range)});
const item = (i: {path:string; name:string; selectionRange:Range; fromRanges:Range[]}) => ({path:i.path,name:i.name,range:range(i.selectionRange),calls:i.fromRanges.map(range)});

async function javaDoc(ctx: Context, path: string, requireIdle = false) {
  if (!path.endsWith(".java")) fail("invalid_arguments", "Select a Java source file");
  const h = await editorFor(ctx,path);
  if (h.ctx.language !== "java" || h.ctx.virtual) fail("unavailable","Java source editor required");
  const ids = await call(commands.lspDocumentServers(h.ctx.doc));
  await refreshServers();
  const provider = await until(ctx, useServers.subscribe, () => {
    const servers = useServers.getState().servers;
    const attached = ids.map(id=>servers.get(id)).filter(s=>s?.name === "jdtls" || s?.name === "java-analyzer");
    const ready = attached.find(s=>s?.status === "ready" || (!requireIdle && s?.status === "busy"));
    if (ready) return {id:ready.id,name:ready.name,status:ready.status};
    if (attached.length && attached.every(s=>s && ["missing","misconfigured","crashed","stopped"].includes(s.status)))
      fail("unavailable","No Java language server is running");
    if (!ids.length) fail("not_ready","No Java language server attached");
  });
  if (visibleEditor() !== h) fail("target_changed","Editor changed while waiting for the language server");
  return {h, doc:h.ctx.doc,provider};
}
async function at(ctx:Context,p:{path:string;line:number;column?:number}) {
  const source = await javaDoc(ctx,p.path);
  const pos = offsetToPos(source.h.view.state.doc,offset(source.h,p.line,p.column ?? 1));
  return {...source,pos};
}
const navigationPoint={...point,otherPath:"string?",targetLine:"positive?",targetColumn:"positive?"} as const;
interface PickDestination {otherPath?:string;targetLine?:number;targetColumn?:number}
async function follow(ctx:Context,p:PickDestination,targets:readonly {path:string;range:Range}[]){
  if(!p.otherPath){
    if(p.targetLine!==undefined || p.targetColumn!==undefined) fail("invalid_arguments","Destination line/column require otherPath");
    return {};
  }
  const hits=targets.filter(t=>t.path===p.otherPath && (p.targetLine===undefined || t.range.start.line+1===p.targetLine) && (p.targetColumn===undefined || t.range.start.col+1===p.targetColumn));
  const at=hits[0]?.range.start;
  if(!at) fail("no_target","Requested destination is not a semantic result");
  if(hits.some(h=>h.range.start.line!==at.line||h.range.start.col!==at.col)) fail("ambiguous_target","Specify targetLine and targetColumn from the results");
  return {navigation:await reveal(ctx,p.otherPath,location(at))};
}
function goto(kind:"definition"|"declaration"|"typeDefinition"|"implementation") {
  return command("trusted",navigationPoint,async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    const locations = kind === "implementation"
      ? await cancellable(ctx,id=>call(commands.lspGotoImplementation(id,doc,pos,new Channel<Location[]>())))
      : await call(commands.lspGoto(doc,pos,kind,true));
    return {provider,locations:locations.map(target),...await follow(ctx,p,locations)};
  });
}
function hierarchy(types:boolean,direction:"incoming"|"outgoing") {
  return command("trusted",navigationPoint,async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    if (types) {
      const types = await cancellable(ctx,id=>call(commands.lspTypeHierarchy(id,doc,pos,direction)));
      return { provider, items:types.map(item),...await follow(ctx,p,types.map(t=>({path:t.path,range:t.selectionRange}))) };
    }
    const calls = await cancellable(ctx,id=>call(commands.lspCallHierarchy(id,doc,pos,direction)));
    return { provider, root:calls.root && item(calls.root), items:calls.items.map(item), incomplete:calls.incomplete,...await follow(ctx,p,calls.items.map(t=>({path:t.path,range:t.selectionRange}))) };
  });
}

async function readDocument(path:string) {
  const meta=useDocMeta.getState()[path];
  const snapshot=meta && await call(commands.docSnapshot(meta.doc));
  if(snapshot?.readOnly || snapshot?.tooLarge || (snapshot && snapshot.path!==path)) fail("forbidden","Target is not a writable local document");
  const text=snapshot?.text ?? await call(commands.fsReadText(path));
  return Text.of(text.split(/\r\n?|\n/));
}

/** Apply declarative edits from the document's server only. Never execute the command payload of a code action. */
async function workspaceChange(ctx:Context,edit:WorkspaceEdit,h:TextEditorHandle,before:Text,apply:boolean) {
  const files=edit.files.map(f=>{
    if(f.kind!=="edit" || !f.path.startsWith(ctx.project+"/") || /\/\./.test(f.path) || !f.path.endsWith(".java"))
      fail("confirmation_required","Structural and external changes require interactive review");
    return {path:f.path,ranges:f.edits.map(e=>range(e.range))};
  });
  if (!files.length) fail("unavailable","The language server returned no edits");
  if (!apply) return files;
  check(ctx,"edit");
  const expected=new Map<string,Text>();
  for(const f of edit.files){
    if(f.kind!=="edit" || expected.has(f.path) || await call(commands.fsCanonicalize(f.path))!==f.path) fail("forbidden","Linked or multi-step edits require interactive review");
    const prior=await readDocument(f.path);
    const changes=textEditsToChanges(prior,f.edits);
    if(!changes.length || changes.length!==f.edits.length) fail("conflict","Overlapping or outdated edits");
    expected.set(f.path, ChangeSet.of(changes,prior.length).apply(prior));
  }
  if (visibleEditor()!==h || h.view.state.doc!==before) fail("conflict","Document changed during preparation");
  check(ctx,"edit");
  await call(commands.applyWorkspaceEdit(edit));
  for(const [path,post] of expected) {
    if (!post.eq(await readDocument(path))) fail("not_applied","Result changed or could not be verified; inspect affected files",{files});
  }
  return files;
}
const actionRange={...point,endLine:"positive?",endColumn:"positive?"} as const;
async function queryActions(ctx:Context,p:{path:string;line:number;column?:number;endLine?:number;endColumn?:number},only:string[]) {
  const {h,doc,provider}=await javaDoc(ctx,p.path);
  const before=h.view.state.doc;
  const {from,to}=bounds(h,p);
  const result=await cancellable(ctx,request=>call(commands.lspCodeActionQuery(request,doc,offsetsToRange(before,from,to),only)));
  if(h.view.state.doc!==before || h!==visibleEditor()) fail("conflict","The selected code changed");
  const actions=result.actions.filter(a=>a.server===provider.id && !a.disabledReason);
  return {provider,h,before,actions};
}
const actionInfo=(a:CodeAction)=>({title:a.title,kind:a.kind,preferred:a.isPreferred,refactoring:classifyAction(a),operation:a.command ? "interactive" : a.edit ? "edit" : "resolve"});

export const javaCommands = {
  "java.actions":command("trusted",actionRange,async(ctx,p)=>{
    const {actions,provider}=await queryActions(ctx,p,[]);
    return {provider,items:actions.map(actionInfo)};
  }),
  "java.applyAction":command("edit",{...actionRange,title:"string?",kind:"string?",refactoring:"string?"},async(ctx,p)=>{
    if(p.kind && !/^(?:quickfix|refactor|source)(?:\.[A-Za-z]+)*$/.test(p.kind)) fail("invalid_arguments","Invalid code action kind");
    if(!(p.title || p.kind || p.refactoring)) fail("invalid_arguments","Select an exact action title, kind or refactoring");
    const {actions,provider,h,before}=await queryActions(ctx,p,p.refactoring?["refactor"]:p.kind?[p.kind]:[]);
    const selected=actions.filter(a=>(!p.title || a.title===p.title) && (!p.kind || a.kind===p.kind) && (!p.refactoring || classifyAction(a)===p.refactoring));
    const [picked]=selected;
    if(!picked) fail("unavailable","This Java server offered no matching action");
    if(selected.length!==1) fail("ambiguous_target","Choose by exact title and kind",selected.map(actionInfo));
    const action=picked.edit || picked.command ? picked : await call(commands.lspResolveCodeAction(h.ctx.doc,picked));
    if(action.command || action.disabledReason || !action.edit || action.server!==provider.id) fail("confirmation_required","Only declarative Java edits are allowed; run interactive actions in the IDE");
    const files=await workspaceChange(ctx,action.edit,h,before,true);
    return {provider,action:actionInfo(action),files,verified:true};
  }),
  "java.organizeImports":command("edit",pathArg,async(ctx,{path})=>{
    const {h,provider}=await javaDoc(ctx,path);
    const before=h.view.state.doc;
    const edits=await cancellable(ctx,id=>call(commands.lspSourceActionText(path,before.toString(),"source.organizeImports",id)));
    if(!edits.length) return {provider,path,changed:false,edits:0};
    const files=await workspaceChange(ctx,{files:[{kind:"edit",path,edits}]},h,before,true);
    return {provider,path,changed:true,edits:edits.length,files};
  }),
  "code.cleanupFile":command("edit",{path:"string",optimizeImports:"boolean?",reformat:"boolean?"},async(ctx,p)=>{
    const {h,provider}=await javaDoc(ctx,p.path);
    const start=h.view.state.doc;
    let organized=0;
    if(p.optimizeImports!==false){
      const before=h.view.state.doc;
      const edits=await cancellable(ctx,id=>call(commands.lspSourceActionText(p.path,before.toString(),"source.organizeImports",id)));
      if(edits.length){
        await workspaceChange(ctx,{files:[{kind:"edit",path:p.path,edits}]},h,before,true);
        organized=edits.length;
      }
    }
    let reformatted=false;
    if(p.reformat!==false){
      const beforeFmt=h.view.state.doc;
      reformatted=!!(await editorService().reformat?.(p.path)) && !beforeFmt.eq(h.view.state.doc);
      await h.view.state.facet(documentSynced)?.();
    }
    return {provider,path:p.path,organized,reformatted,changed:!start.eq(h.view.state.doc),...editorState()};
  }),
  "code.expressionTypeInfo":command("trusted",point,async(ctx,p)=>{
    const {doc,pos,provider}=await at(ctx,p);
    const hover=await cancellable(ctx,id=>call(commands.lspHover(id,doc,pos)));
    const info=extractTypeInfo(hover?.contents);
    if(!hover || !info) fail("no_target","No type information at this location");
    return {provider,type:info.text,language:info.language,range:hover.range && range(hover.range)};
  }),
  "navigate.superMethod":command("trusted",navigationPoint,async(ctx,p)=>{
    const {doc,pos,provider}=await at(ctx,p);
    const outline=await call(commands.docOutline(doc));
    const {method,type}=memberAt(outline,pos);
    if(!type) fail("no_target","No enclosing type at this location");
    const withDoc=async <T,>(path:string,fn:(d:number)=>Promise<T>):Promise<T>=>{
      const open=editorsFor(path)[0];
      if(open) return fn(open.ctx.doc);
      const info=await call(isVirtualUri(path)?commands.docOpenVirtual(path):commands.docOpen(path));
      try{return await fn(info.id);}finally{void commands.docClose(info.id);}
    };
    const deps=withdrawnLevelsEmpty({
      supertypes:(path,pt)=>withDoc(path,d=>call(commands.lspTypeHierarchy(nextRequestId(),d,pt,"incoming"))),
      outline:(path)=>withDoc(path,d=>call(commands.docOutline(d))),
    });
    const locs=method
      ? await superMethods(p.path,type.selection_range.start,methodSignature(method.name,method.detail),deps)
      : (await deps.supertypes(p.path,type.selection_range.start)).map(s=>({path:s.path,range:s.selectionRange,uri:s.uri??null}));
    if(!locs.length) fail("no_target","No super method or supertype found");
    return {provider,locations:locs.map(target),...await follow(ctx,p,locs)};
  }),
  "view.showBytecode":command("trusted",point,async(ctx,p)=>{
    const {h,doc,pos}=await at(ctx,p);
    const outline=await call(commands.docOutline(doc));
    const types=enclosingTypes(outline,pos);
    if(!types.length) fail("no_target","No Java class at this location");
    const text=h.view.state.doc.toString();
    const rel=relativePath(ctx.project!,p.path);
    const module=jvmModuleDir(rel,await call(commands.runConfigs()));
    const test=/(^|\/)src\/test\//.test(rel);
    const cls=binaryName(text,types);
    const found=await cancellable(ctx,id=>call(commands.javaClassFile(module,test,p.path,cls,id)));
    if(found.kind==="missing") fail("unavailable",`${types.join("$")} is not compiled yet`);
    return {className:cls,module,test,classFile:found.path,stale:found.stale};
  }),

  "java.symbols": command("trusted",{query:"string",...pagination},async(ctx,{query,offset,limit})=>{
    const found=await cancellable(ctx,id=>call(commands.lspWorkspaceSymbols(id,query)));
    const result=page(found,offset,limit);
    return {provider:"lsp",...result,items:result.items.map(s=>({name:s.name,kind:s.kind,container:s.container,...target(s.location)}))};
  }),
  "java.jdks": command("window",{}, async()=> (await call(commands.sdkDetect("jdk"))).map(({name,path,version})=>({name,path,version}))),
  "java.servers": command("project",{},async()=> (await call(commands.lspServers())).filter(s=>s.languages.includes("java")).map(({id,name,status,root,pid})=>({id,name,status,root,pid}))),
  "java.ready": command("trusted",pathArg,async(ctx,p)=> (await javaDoc(ctx,p.path,true)).provider),
  "java.outline": command("trusted",pathArg,async(ctx,p)=>call(commands.docOutline((await editorFor(ctx,p.path)).ctx.doc))),
  "java.definition": goto("definition"),
  "java.declaration": goto("declaration"),
  "java.typeDefinition": goto("typeDefinition"),
  "java.implementation": goto("implementation"),
  "java.supertypes": hierarchy(true,"incoming"),
  "java.subtypes": hierarchy(true,"outgoing"),
  "java.callers": hierarchy(false,"incoming"),
  "java.callees": hierarchy(false,"outgoing"),
  "java.hover": command("trusted",point,async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    const hover = await cancellable(ctx,id=>call(commands.lspHover(id,doc,pos)));
    return {provider,contents:hover?.contents ?? null,range:hover?.range && range(hover.range)};
  }),
  "java.signature": command("trusted",point,async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    return {provider,signature:await call(commands.lspSignatureHelp(doc,pos))};
  }),
  "java.references": command("trusted",{...navigationPoint,...pagination,includeDeclaration:"boolean?",libraries:"boolean?"},async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    const refs = await cancellable(ctx,id=>call(commands.lspReferences(id,doc,pos,p.includeDeclaration ?? false,true,p.libraries ?? false,new Channel<References>())));
    const result = page(refs.locations,p.offset,p.limit);
    return {provider,...result,items:result.items.map(target), incomplete:refs.incomplete, librariesSkipped:refs.librariesSkipped,...await follow(ctx,p,refs.locations)};
  }),
  "code.smartTypeCompletion":command("trusted",{...point,...pagination},async(ctx,p)=>{
    const {h,doc,pos,provider}=await at(ctx,p);
    const state=h.view.state;
    const input=new CompletionContext(state,offset(h,p.line,p.column??1),true);
    const list=await cancellable(ctx,id=>call(commands.lspCompletion(id,doc,pos,null)));
    const result=await smartMatches(input,doc,list.items,()=>ctx.signal.aborted||h.view.state.doc!==state.doc);
    check(ctx,"trusted");
    if(visibleEditor()!==h || h.view.state.doc!==state.doc) fail("target_changed","Completion document changed");
    if(!result) fail("no_target","No expected type at this location");
    const matches=page(result.items,p.offset,p.limit);
    return {provider,expected:result.expected,...matches,items:matches.items.map(i=>({label:i.label,kind:i.kind,secondary:result.lower.has(i)})),incomplete:list.isIncomplete};
  }),
  "java.completion": command("trusted",{...point,...pagination,prefix:"string?"},async(ctx,p)=>{
    const {doc,pos,provider} = await at(ctx,p);
    const list = await cancellable(ctx,id=>call(commands.lspCompletion(id,doc,pos,null)));
    const prefix = p.prefix?.toLowerCase();
    const result = page(prefix ? list.items.filter(i=>i.label.toLowerCase().startsWith(prefix)) : list.items, p.offset,p.limit);
    return {provider,...result,items:result.items.map(({label,kind,labelDetail,labelDescription})=>({label,kind,labelDetail,labelDescription})), incomplete:list.isIncomplete};
  }),
  "java.diagnostics": command("trusted",{...pathArg,waitForProblem:"boolean?",severity:"string?",...pagination},async(ctx,p)=>{
    if (p.severity && !["error","warning","information","hint"].includes(p.severity)) fail("invalid_arguments","Unknown diagnostic severity");
    const {provider} = await javaDoc(ctx,p.path);
    const diagnostics = await until(ctx,wake=>subscribeDiagnostics(p.path,wake),()=>{
      const current=diagnosticsFor(p.path);
      const list=p.severity ? current.filter(x=>x.severity===p.severity) : current;
      if (list.length || !p.waitForProblem) return list;
    });
    const result = page(diagnostics,p.offset,p.limit);
    return {provider,...result,items:result.items.map(d=>({source:d.source,code:d.code,message:d.message,severity:d.severity,range:range(d.range)}))};
  }),
  "java.mapper": command("trusted",navigationPoint,async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    const {state}=h.view;
    const pos=offset(h,p.line,p.column??1);
    const tree=ensureSyntaxTree(state,pos,150);
    if (!tree) fail("not_ready","Syntax tree not ready");
    const ref=mapperAt(state.doc,tree,pos);
    if (!ref) fail("unavailable","Place the caret in a MyBatis statement id or Java interface method name");
    const targets=await mapperDestinations(ref);
    if (h!==visibleEditor() || h.view.state.doc!==state.doc) fail("conflict","Source changed during navigation");
    return {namespace:ref.namespace,method:ref.method,source:ref.source,locations:targets.map(target),...await follow(ctx,p,targets)};
  }),
  "java.spring": command("trusted",pathArg,async(ctx,p)=>{
    const {doc,provider} = await javaDoc(ctx,p.path);
    const [beans,events,advice] = await Promise.all([
      cancellable(ctx,id=>call(commands.lspSpringBeanMarkers(id,doc))),
      cancellable(ctx,id=>call(commands.lspSpringEventMarkers(id,doc))),
      cancellable(ctx,id=>call(commands.lspSpringAopMarkers(id,doc))),
    ]);
    return {provider,beans,events,advice};
  }),
  "java.rename": command("trusted",{...point,name:"string",apply:"boolean?"},async(ctx,p)=>{
    if (p.apply) check(ctx,"edit");
    if (!/^[\p{ID_Start}_$][\p{ID_Continue}$]*$/u.test(p.name)) fail("invalid_arguments","Not a Java identifier");
    const {doc,pos,provider,h} = await at(ctx,p);
    const snapshot = h.view.state.doc;
    const result = await cancellable(ctx,id=>call(commands.lspRename(id,doc,pos,p.name)));
    if (p.apply && (result.incomplete || result.preview)) fail("confirmation_required","The rename needs interactive review");
    const files=await workspaceChange(ctx,result.edit,h,snapshot,!!p.apply);
    return { provider, files, incomplete:result.incomplete, applied:!!p.apply, verified:!!p.apply };
  }),
};
