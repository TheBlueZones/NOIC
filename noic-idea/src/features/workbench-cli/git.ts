import {addList,changedRels,DEFAULT_LIST_ID,editList,flushChangelists,moveFiles,perforceRoot,removeList,setActiveList,updateChangelists,useChangelists,validateListName} from "@/features/vcs/changelists";
import { diffInput, workingDiffData, type DiffData } from "@/features/vcs/diffInput";
import { gotoChange } from "@/features/vcs/gutter";
import { openLogTab, selectGitTab, useGitLog, goToRef, setLogFilters, toggleCherryHighlight } from "@/features/vcs/logStore";
import { refreshNow, useVcs } from "@/features/vcs/store";
import { selectionHistoryInput } from "@/features/vcs/selectionHistoryKind";
import { editorFor, editorState, reveal, visibleEditor } from "./editor";
import { displayPanel } from "./window";
import { EditorView } from "@codemirror/view";
import { useReqWorkbench, type WorkbenchTab } from "@/features/req-workbench/store";
import { executeActionOrThrow } from "@/platform/actions";
import { call, commands } from "@/platform/ipc";
import { editorService, maybeEditorService } from "@/workbench/contributions";
import { isToolWindowVisible, showToolWindow } from "@/workbench/toolwindows/store";
import { cancellable, check, command, fail, page, pagination, rendered, type Context } from "./protocol";

/** Count rendered CodeMirror lines, not just documents in the model. Never return source text. */
export function diffState() {
  const input = maybeEditorService()?.activeInput?.();
  if (input?.kind !== "diff") return null;
  const root = [...document.querySelectorAll<HTMLElement>("[data-workbench-diff]")].find(n=>n.offsetWidth && n.offsetHeight);
  if (!root) return null;
  const boxes = [...root.querySelectorAll<HTMLElement>(".cm-editor")].filter(n=>n.clientWidth && n.clientHeight);
  const panes = boxes.sort((a,b)=>a.getBoundingClientRect().left-b.getBoundingClientRect().left).flatMap(node=>{
    const view = EditorView.findFromDOM(node);
    if (!view) return [];
    const bounds = view.scrollDOM.getBoundingClientRect();
    const pos = view.state.selection.main.head;
    const caret = view.coordsAtPos(pos);
    const viewport=view.contentDOM.getBoundingClientRect();
    const gutter=node.querySelector(".cm-gutters")?.getBoundingClientRect();
    const bodyLeft=Math.max(bounds.left,viewport.left,gutter?.right ?? bounds.left);
    const bodyRight=Math.min(bounds.right,viewport.right);
    const top=Math.max(bounds.top,0),bottom=Math.min(bounds.bottom,window.innerHeight);
    const sample=document.createRange();
    let visibleLines=0, maxTextWidth=0;
    for (const line of view.contentDOM.querySelectorAll(".cm-line")) {
      const box = line.getBoundingClientRect();
      if (!box.height || !box.width || box.bottom<=top || box.top>=bottom || !line.textContent?.trim()) continue;
      sample.selectNodeContents(line);
      const text=sample.getBoundingClientRect();
      const readable=Math.min(text.right,bodyRight)-Math.max(text.left,bodyLeft);
      if (text.height && readable>0) {visibleLines++;maxTextWidth=Math.max(maxTextWidth,readable);}
    }
    return [{width:bounds.width,height:bounds.height,bodyWidth:Math.max(0,bodyRight-bodyLeft),visibleLines,maxTextWidth,lines:view.state.doc.lines,
      selectedLine:view.state.doc.lineAt(pos).number, selectionVisible:!!caret && caret.top>=top && caret.bottom<=bottom && caret.left>=bodyLeft-1 && caret.left<bodyRight,
      background:getComputedStyle(view.dom).backgroundColor,foreground:getComputedStyle(view.contentDOM).color}];
  });
  const data = input.data as {path?:string;lineSide?:string;line?:number;mode?:string}|undefined;
  const selected = data?.lineSide === "left" ? panes[0] : panes.at(-1);
  return {path:data?.path,mode:data?.mode,panes,side:data?.lineSide,targetLine:data?.line == null ? null : data.line+1,
    targetVisible:data?.line != null && selected?.selectedLine===data.line+1 && selected.selectionVisible};
}

async function stage(ctx:Context,path:string,staged:boolean) {
  const current = async()=> (await call(commands.vcsStatus())).find(s=>s.path===path);
  const before = await current();
  if (!before || !(staged ? before.unstaged : before.staged)) fail("unavailable","There is no matching local change");
  check(ctx,"git");
  await call(staged ? commands.vcsStage([path]) : commands.vcsUnstage([path]));
  const after = await current();
  if (staged ? after?.unstaged : after?.staged) fail("not_applied","Index state could not be verified");
  return {path,before,after:after ?? null};
}
async function review(ctx:Context) {
  const overview = await call(commands.reqWorkbenchOverview());
  if (!overview.diffs.some(d=>d.baseInfo.repoRoot===ctx.project)) fail("unavailable","The selected project is not part of the active requirement");
  return overview;
}
async function tab(ctx:Context,section:string) {
  if (!["overview","cr","java","diff","evidence"].includes(section)) fail("invalid_arguments","Unknown review tab");
  await review(ctx);
  check(ctx,"trusted");
  if (!isToolWindowVisible("reqWorkbench")) showToolWindow("reqWorkbench",false);
  const store = useReqWorkbench.getState();
  await store.refresh();
  store.setTab(section as WorkbenchTab);
  return rendered(ctx,()=>{
    const panel = document.querySelector<HTMLElement>('[data-testid="req-workbench-root"]');
    if (panel?.clientHeight && panel.clientWidth && useReqWorkbench.getState().tab===section)
      return {tab:section,width:panel.clientWidth,height:panel.clientHeight};
  });
}
function moveDiff(next:boolean) {
  return command("trusted",{},async ctx=>{
    const before = diffState();
    if (!before) fail("no_editor","No visible diff");
    await executeActionOrThrow(next ? "diff.nextDifference" : "diff.prevDifference");
    return rendered(ctx,()=>{
      const after = diffState();
      if (after?.panes.some((p,i)=>p.selectionVisible && p.selectedLine!==before.panes[i]?.selectedLine)) return after;
    });
  });
}

/** Only full object names, HEAD and names read out of this repository. No revision expressions. */
async function revision(ctx:Context,ref:string){
  if(ref==="HEAD" || /^[a-f0-9]{40}(?:[a-f0-9]{24})?$/.test(ref)) return ref;
  if(ref.startsWith("-") || /[:~^{}@\s]/.test(ref)) fail("invalid_arguments","Use HEAD, a local ref name or a complete object id");
  const refs=await call(commands.vcsLogRefs(ctx.project));
  for (const key of [ref,"refs/heads/"+ref,"refs/remotes/"+ref,"refs/tags/"+ref]){
    if(Object.hasOwn(refs,key) && /^[a-f0-9]{40,64}$/.test(refs[key]!)) return refs[key]!;
  }
  fail("no_target","Unknown revision in this project");
}
function requireGit(ctx:Context) {
  const ws=useVcs.getState();
  if (ws.root!==ctx.project || !ctx.project || !ws.roots.includes(ctx.project) || (ws.kinds[ctx.project] ?? "git")!=="git") fail("no_target","Select a Git project root");
}
async function viewDiff(ctx:Context,data:DiffData,line:number|undefined,side:string|undefined,swap=false){
  if(side!==undefined && side!=="left" && side!=="right") fail("invalid_arguments","side: left or right");
  if(swap) [data.left,data.right]=[data.right,data.left];
  check(ctx,"trusted");
  const next=diffInput({...data,mode:"split",line:line===undefined?undefined:line-1,lineSide:side ?? "right",revealToken:ctx.id});
  await editorService().openInput(next,{focus:false,preview:false});
  return rendered(ctx,()=>{
    if(editorService().activeInput?.()?.key!==next.key) fail("target_changed","Selected diff closed");
    const result=diffState();
    if(result?.path!==data.path || result.panes.length!==2 || result.panes.some(p=>!p.bodyWidth)) return;
    const selected=side==="left" ? result.panes[0] : result.panes[1];
    if(line!==undefined && selected && line>selected.lines && result.panes.some(p=>p.visibleLines)) fail("invalid_arguments","Line outside this revision");
    if(!result.panes.some(p=>p.visibleLines) || (line!==undefined && !result.targetVisible)) return;
    return result;
  });
}
const gitFile={path:"string",line:"positive?",side:"string?"} as const;

type LocalLists=ReturnType<typeof useChangelists.getState>["state"];
function writableLists(ctx:Context){
  requireGit(ctx);
  const {loaded,root,state}=useChangelists.getState();
  if(!loaded || root!==ctx.project || perforceRoot()) fail("unavailable","Local Git change lists are not available here");
  return state;
}
function existingList(state:LocalLists,id:string){
  return state.lists.find(l=>l.id===id) ?? fail("no_target","No such change list");
}
function listName(state:LocalLists,name:string,id?:string){
  const conflict=validateListName(state,name,id);
  if(conflict) fail("conflict",conflict);
  if(name.length>180 || /[\x00-\x1f]/.test(name)) fail("invalid_arguments","Expected a short single-line name");
  return name.trim();
}
async function saveLists(ctx:Context,expected:LocalLists,next:LocalLists){
  check(ctx,"git");
  if (writableLists(ctx)!==expected) fail("conflict","Change lists have changed");
  updateChangelists(()=>next);
  await flushChangelists();
  const saved=await call(commands.vcsChangelistsLoad());
  const files=Object.entries(saved.files ?? {});
  if(saved.active!==next.active || saved.lists.length!==next.lists.length ||
    !saved.lists.every((l,i)=>l.id===next.lists[i]?.id && l.name===next.lists[i]?.name && l.comment===next.lists[i]?.comment) ||
    files.length!==Object.keys(next.files??{}).length || !files.every(([p,id])=>next.files?.[p]===id))
    fail("not_applied","Saved change lists differ; inspect state before retrying");
  return {active:saved.active,lists:saved.lists.map(({id,name})=>({id,name}))};
}

const vcsExtra={
  "vcs.changelist.new":command("git",{name:"string",active:"boolean?"},async(ctx,{name,active})=>{
    const state=writableLists(ctx);
    const added=addList(state,listName(state,name),{makeActive:active});
    return {id:added.id,...await saveLists(ctx,state,added.state)};
  }),
  "vcs.changelist.edit":command("git",{list:"string",name:"string"},async(ctx,{list,name})=>{
    const state=writableLists(ctx);
    const current=existingList(state,list);
    return saveLists(ctx,state,editList(state,list,listName(state,name,list),current.comment ?? ""));
  }),
  "vcs.changelist.setActive":command("git",{list:"string"},async(ctx,{list})=>{
    const state=writableLists(ctx);
    existingList(state,list);
    return saveLists(ctx,state,setActiveList(state,list));
  }),
  "vcs.changelist.move":command("git",{list:"string",path:"string"},async(ctx,{list,path})=>{
    const status=await call(commands.vcsStatus());
    const state=writableLists(ctx);
    const rel=path.slice(ctx.project!.length+1);
    existingList(state,list);
    if(!changedRels(status,ctx.project!).includes(rel)) fail("unavailable","Only tracked changes may be assigned");
    const result=await saveLists(ctx,state,moveFiles(state,[rel],list));
    return {...result,path,list};
  }),
  "vcs.changelist.delete":command("git",{list:"string",name:"string"},async(ctx,{list,name})=>{
    const state=writableLists(ctx);
    if(existingList(state,list).name!==name) fail("conflict","List name differs");
    if(list===DEFAULT_LIST_ID || list===state.active || Object.values(state.files??{}).includes(list)) fail("confirmation_required","Only empty, inactive personal lists can be removed here");
    return saveLists(ctx,state,removeList(state,list));
  }),
  "vcs.annotate":command("trusted",{path:"string",show:"boolean?"},async(ctx,p)=>{
    requireGit(ctx);
    const editor=await editorFor(ctx,p.path);
    const {annotationsShown,toggleAnnotations}=await import("@/features/vcs/blame");
    check(ctx,"trusted");
    if(visibleEditor()!==editor) fail("target_changed","Selected editor changed");
    const before=annotationsShown(editor.view);
    const show=p.show??!before;
    if(show!==before) await toggleAnnotations(editor.view,p.path);
    if(visibleEditor()!==editor || annotationsShown(editor.view)!==show) fail("not_applied","No change to annotations");
    return {path:p.path,annotations:show};
  }),
  "vcs.log.highlightNotCherryPicked":command("trusted",{source:"string?",enabled:"boolean",...pagination},async(ctx,p)=>{
    requireGit(ctx);
    const source=p.source;
    if(p.enabled) {
      if(!source || source==="HEAD") fail("invalid_arguments","Select a source branch from git.refs");
      await revision(ctx,source);
    }
    check(ctx,"trusted");
    const state=useGitLog.getState();
    const tab=state.logTabs.find(t=>t.id===state.shownLog);
    if(tab?.comparison || tab?.repo && tab.repo!==ctx.project || tab?.repositories?.some(repo=>repo!==ctx.project)) fail("unavailable","Select this project's main log first");
    if(state.cherryHighlight && (!p.enabled || state.cherryHighlight.source!==source)) await toggleCherryHighlight();
    if(p.enabled && source && !useGitLog.getState().cherryHighlight) {
      check(ctx,"trusted");
      if(useGitLog.getState().shownLog!==state.shownLog) fail("target_changed","Git log changed");
      setLogFilters({branches:[source],repoRanges:undefined,repositories:[ctx.project!]});
      const {filters}=useGitLog.getState();
      if(filters.branches.length!==1 || filters.branches[0]!==source || filters.range || filters.repoRanges) fail("not_applied","Branch filter was not applied");
      await toggleCherryHighlight();
    }
    const {shownLog,cherryHighlight}=useGitLog.getState();
    if(shownLog!==state.shownLog || !!cherryHighlight!==p.enabled || cherryHighlight && (cherryHighlight.source!==source || !cherryHighlight.unmatched)) fail("not_applied","Could not compare this source branch");
    const ids=cherryHighlight?.unmatched?.get(ctx.project!)??new Set<string>();
    return {enabled:!!cherryHighlight,source:cherryHighlight?.source??null,...page(Array.from(ids),p.offset,p.limit)};
  }),
  "git.head":command("trusted",{},async(ctx)=>{
    const info=await call(commands.vcsBranchInfo(ctx.project));
    const {head,headCommit,upstream,ahead,behind,operation}=info;
    return {head,headCommit,upstream,ahead,behind,operation};
  }),
  "git.refs":command("trusted",pagination,async(ctx,p)=>page(Object.entries(await call(commands.vcsLogRefs(ctx.project))).map(([name,id])=>({name,id})),p.offset,p.limit)),
  "git.stashes":command("trusted",pagination,async(ctx,p)=>page((await call(commands.vcsStashes(ctx.project))).map(({id,index,timeMs,base})=>({id,index,timeMs,base})),p.offset,p.limit)),
  "git.changelists":command("trusted",{},async()=>{
    const {lists,active,files}=await call(commands.vcsChangelistsLoad());
    const counts=new Map<string,number>();
    for(const list of Object.values(files ?? {})) counts.set(list,(counts.get(list) ?? 0)+1);
    return {active,lists:lists.map(({id,name})=>({id,name,files:counts.get(id) ?? 0}))};
  }),
  "git.commitFiles":command("trusted",{revision:"string",...pagination},async(ctx,p)=>{
    const id=await revision(ctx,p.revision);
    const files=await call(commands.vcsCommitFiles(ctx.project,id));
    return {revision:id,...page(files.map(({path,kind,oldPath})=>({path,kind,oldPath})),p.offset,p.limit)};
  }),
  "git.compare":command("trusted",{from:"string",to:"string?",...pagination},async(ctx,p)=>{
    const from=await revision(ctx,p.from);
    const to=p.to && await revision(ctx,p.to);
    const files=await call(to ? commands.vcsDiffRevisions(ctx.project,from,to) : commands.vcsDiffWithWorktree(ctx.project,from));
    return {from,to:to ?? "worktree",...page(files.map(({path,kind,oldPath})=>({path,kind,oldPath})),p.offset,p.limit)};
  }),
  "git.history":command("trusted",{path:"string",line:"positive",endLine:"positive?",...pagination},async(ctx,{path,line,endLine=line,offset,limit})=>{
    const h=await editorFor(ctx,path);
    if(endLine<line || endLine>h.view.state.doc.lines) fail("invalid_arguments","Invalid history range");
    const lines:[number,number]=[line-1,endLine-1];
    const text=h.view.state.doc.toString();
    const {diffs,rest,head}=await cancellable(ctx,id=>call(commands.vcsBlockHistorySummary(id,path,text,lines)));
    check(ctx,"trusted");
    const input=selectionHistoryInput({path,text,lines});
    await editorService().openInput(input,{focus:false});
    if(editorService().activeInput?.()?.key!==input.key) fail("not_applied","History did not open");
    return {head,line,endLine,...page([...diffs,...rest].map(({id,timeMs})=>({id,timeMs})),offset,limit)};
  }),
  "git.refresh":command("trusted",{},async ctx=>{
    requireGit(ctx);
    await refreshNow();
    const state=useVcs.getState();
    if(state.error) fail("not_applied","Could not refresh this repository");
    return {project:state.root,changes:state.status.length,head:state.branch?.head,commit:state.branch?.headCommit};
  }),
  "git.panel":command("trusted",{tab:"string",path:"string?",revision:"string?"},async(ctx,{tab,path,revision:rev})=>{
    requireGit(ctx);
    if(!["console","log","history","worktrees"].includes(tab) || (tab==="history")!==!!path || (rev && tab!=="log")) fail("invalid_arguments","Choose console, log, worktrees or history + path");
    const commit=rev && await revision(ctx,rev);
    check(ctx,"trusted");
    const id=path ? openLogTab("history",path) : tab;
    selectGitTab(id);
    displayPanel(ctx,"git",true);
    if(commit && !await goToRef(commit,ctx.project)) fail("no_target","Revision not found in this log");
    return rendered(ctx,()=>{
      const state=useGitLog.getState();
      if(state.tab!==id || !isToolWindowVisible("git")) return;
      return {tab,id,path,commit:commit||null};
    });
  }),
  "diff.open":command("trusted",{...gitFile,version:"string?",from:"string?",to:"string?"},async(ctx,p)=>{
    requireGit(ctx);
    const {path,line,side,from,to,version}=p;
    if((version && (from || to)) || (to && !from) || (version!==undefined && version!=="staged" && version!=="unstaged" && version!=="worktree")) fail("invalid_arguments","Use staged, unstaged, worktree, or from / to");
    const data:DiffData=from ? {path,left:{type:"rev",rev:await revision(ctx,from)},right:to ? {type:"rev",rev:await revision(ctx,to)} : {type:"worktree"}} : workingDiffData(path,undefined,version==="worktree" ? undefined : version);
    return viewDiff(ctx,data,line,side);
  }),
  "diff.compareFiles":command("trusted",{...gitFile,otherPath:"string"},async(ctx,p)=>{
    if(p.path===p.otherPath) fail("invalid_arguments","Choose two distinct files");
    return viewDiff(ctx,{path:p.path,left:{type:"file",path:p.path},right:{type:"file",path:p.otherPath}},p.line,p.side);
  }),
  "diff.swapSides":command("trusted",{path:"string"},async(ctx,p)=>{
    const data=editorService().activeInput?.()?.data as DiffData | undefined;
    if(!data || !diffState() || data.path!==p.path || data.middle || data.chain) fail("unavailable","Select a two-way file diff without a chain");
    return viewDiff(ctx,{...data},undefined,undefined,true);
  }),
  "diff.jumpToSource":command("trusted",{path:"string"},async(ctx,p)=>{
    const data=editorService().activeInput?.()?.data as DiffData | undefined;
    const state=diffState();
    if(!state || !data || data.path!==p.path || data.right.type!=="worktree") fail("unavailable","Select a working-tree diff");
    const target=state.panes.at(-1);
    if(!target) fail("not_ready","Diff has not loaded");
    return reveal(ctx,p.path,{line:target.selectedLine,column:1});
  }),
  "diff.focusOppositePane":command("trusted",{},async()=>{
    const state=diffState();
    if(!state || state.panes.length<2) fail("no_editor","No two-pane diff is open");
    await executeActionOrThrow("diff.focusOppositePane");
    return diffState();
  }),
  "diff.closeEditor":command("trusted",{},async()=>{
    const service=editorService();
    if(!diffState()) fail("no_editor","No diff editor is open");
    if((service.dirtyDocumentIds?.().length ?? 0) || service.dirtyCustomDocumentCount?.())
      fail("confirmation_required","Save pending edits before closing diff");
    await executeActionOrThrow("diff.closeEditor");
    if(diffState()) fail("not_applied","Diff editor did not close");
    return editorState();
  }),
  "diff.nextFile":command("trusted",{},async ctx=>{
    const before=diffState();
    if(!before) fail("no_editor","No diff editor is open");
    await executeActionOrThrow("diff.nextFile");
    return rendered(ctx,()=>{
      const after=diffState();
      if(after && after.path!==before.path) return after;
    });
  }),
  "diff.prevFile":command("trusted",{},async ctx=>{
    const before=diffState();
    if(!before) fail("no_editor","No diff editor is open");
    await executeActionOrThrow("diff.prevFile");
    return rendered(ctx,()=>{
      const after=diffState();
      if(after && after.path!==before.path) return after;
    });
  }),
  "diff.openBlankDiff":command("trusted",{},async ctx=>{
    await executeActionOrThrow("diff.openBlankDiff");
    return rendered(ctx,()=>{
      const state=diffState();
      if(state && state.panes.length===2) return state;
    });
  }),
  "vcs.stageAll":command("git",{},async ctx=>{
    requireGit(ctx);
    const targets=(await call(commands.vcsStatus())).filter(f=>f.path.startsWith(`${ctx.project}/`) && f.unstaged).map(f=>f.path);
    if(!targets.length) fail("unavailable","No unstaged changes to stage");
    check(ctx,"git");
    await call(commands.vcsStage(targets));
    const remaining=(await call(commands.vcsStatus())).filter(f=>targets.includes(f.path) && f.unstaged);
    if(remaining.length) fail("not_applied","Some files remained unstaged");
    return {staged:targets.length,paths:targets};
  }),
  "vcs.stageAllTracked":command("git",{},async ctx=>{
    requireGit(ctx);
    const targets=(await call(commands.vcsStatus())).filter(f=>f.path.startsWith(`${ctx.project}/`) && f.unstaged && f.unstaged!=="untracked").map(f=>f.path);
    if(!targets.length) fail("unavailable","No unstaged tracked changes to stage");
    check(ctx,"git");
    await call(commands.vcsStage(targets));
    const remaining=(await call(commands.vcsStatus())).filter(f=>targets.includes(f.path) && f.unstaged && f.unstaged!=="untracked");
    if(remaining.length) fail("not_applied","Some tracked files remained unstaged");
    return {staged:targets.length,paths:targets};
  }),
  "vcs.nextChange":command("trusted",{path:"string?"},async(ctx,p)=>{
    requireGit(ctx);
    if(!p.path && diffState()) return moveDiff(true).run(ctx);
    if(!p.path) fail("invalid_arguments","Specify path or open a diff editor");
    const h=await editorFor(ctx,p.path);
    const before=h.view.state.selection.main.head;
    if(!gotoChange(h.view,1) || h.view.state.selection.main.head===before) fail("no_target","No next VCS change in this file");
    return {...editorState(),moved:true};
  }),
  "vcs.prevChange":command("trusted",{path:"string?"},async(ctx,p)=>{
    requireGit(ctx);
    if(!p.path && diffState()) return moveDiff(false).run(ctx);
    if(!p.path) fail("invalid_arguments","Specify path or open a diff editor");
    const h=await editorFor(ctx,p.path);
    const before=h.view.state.selection.main.head;
    if(!gotoChange(h.view,-1) || h.view.state.selection.main.head===before) fail("no_target","No previous VCS change in this file");
    return {...editorState(),moved:true};
  }),
};

export const gitCommands = {
  ...vcsExtra,
  "git.roots": command("trusted",{},()=>call(commands.vcsRoots())),
  "git.status": command("trusted",pagination,async(ctx,p)=>page((await call(commands.vcsStatus())).filter(f=>f.path.startsWith(`${ctx.project}/`)),p.offset,p.limit)),
  "git.branches": command("trusted",pagination,async(ctx,p)=>page(await call(commands.vcsBranches(ctx.project)),p.offset,p.limit)),
  "git.tags": command("trusted",pagination,async(ctx,p)=>page(await call(commands.vcsTags(ctx.project)),p.offset,p.limit)),
  "git.worktrees": command("trusted",{},ctx=>call(commands.vcsWorktrees(ctx.project))),
  "git.log": command("trusted",{...pagination,path:"string?"},async(ctx,{offset,limit,path})=>{
    if ((limit ?? 0)>200) fail("invalid_arguments","Maximum history page size: 200");
    const result=await call(commands.vcsLog(ctx.project,{branch:null,path:path ?? null,author:null,text:null,skip:offset ?? 0,limit:limit ?? 50}));
    return result.map(({id,parents,timeMs,refs})=>({id,parents,timeMs,refs}));
  }),
  "git.blame": command("trusted",{path:"string",line:"positive"},async(_,{path,line})=>{
    const entry=(await call(commands.vcsBlame(path,null,null)))[line-1];
    if (!entry) fail("invalid_arguments","Line outside the file");
    return {line,commit:entry.commit,timeMs:entry.timeMs,origin:entry.originPath};
  }),
  "git.stage": command("git",{path:"string"},(ctx,p)=>stage(ctx,p.path,true)),
  "git.unstage": command("git",{path:"string"},(ctx,p)=>stage(ctx,p.path,false)),
  "diff.state": command("project",{},diffState),
  "diff.next": moveDiff(true),
  "diff.previous": moveDiff(false),
  "reqWorkbench.refresh":command("trusted",{},async ctx=>{
    await useReqWorkbench.getState().refresh();
    const {overview,loading,error}=useReqWorkbench.getState();
    if(error || loading || !overview) fail("not_ready","Requirement is not ready");
    const diff=overview.diffs.find(d=>d.baseInfo.repoRoot===ctx.project);
    if(!diff) fail("no_target","Select a repository in the active requirement");
    return {repo:ctx.project,current:overview.cr?.currentItemId,counts:overview.cr?.counts,files:diff.files.length};
  }),
  "review.tab": command("trusted",{tab:"string"},(ctx,p)=>tab(ctx,p.tab)),
  "review.queue": command("trusted",pagination,async(ctx,p)=>{
    const {cr} = await review(ctx);
    const items=(cr?.items ?? []).filter(i=>i.repoRoot===ctx.project).map(i=>({item:i.itemId,path:i.relPath,signature:i.fullSignature,side:i.targetSide,
      line:i.targetSide==="left" ? i.oldStartLine : i.newStartLine,lane:i.lane,status:i.status,canApprove:i.canApprove,reason:i.approveBlockReason,invalidation:i.invalidationReason}));
    return {...page(items,p.offset,p.limit),current:cr?.currentItemId,counts:cr?.counts,allGatesPassed:cr?.gateAllPassed,modifications:cr?.modificationQueue.length};
  }),
  "review.update": command("review",{item:"string",operation:"string",note:"string?"},async(ctx,p)=>{
    const {cr} = await review(ctx);
    const prior = cr?.items.find(i=>i.itemId===p.item && i.repoRoot===ctx.project);
    if (!prior) fail("no_target","No current item under this project");
    if (p.operation==="approve" || p.operation==="exclude") fail("confirmation_required", prior.approveBlockReason || "A human must sign the live item in the IDE");
    if (!["request_modify","add_issue","reopen"].includes(p.operation)) fail("invalid_arguments","Expected request_modify, add_issue or reopen");
    if (!p.note && p.operation!=="reopen") fail("invalid_arguments","A review note is required");
    check(ctx,"review");
    const next=await useReqWorkbench.getState().crAction(p.item,p.operation,p.note);
    const item=next?.items.find(i=>i.itemId===p.item);
    if (!next || !item) fail("not_applied","Review update was rejected");
    return {item:item.itemId,status:item.status,issues:item.issues.length,current:next.currentItemId,queue:next.modificationQueue.length};
  }),
  "review.entries": command("trusted",pagination,async(ctx,p)=>{
    await review(ctx);
    return page((await call(commands.reqWorkbenchJavaEntries())).filter(e=>e.repoRoot===ctx.project),p.offset,p.limit);
  }),
  "review.trace": command("trusted",{signature:"string",depth:"positive?"},async(ctx,p)=>{
    if ((p.depth ?? 6)>12) fail("invalid_arguments","Maximum trace depth: 12");
    await tab(ctx,"java");
    await useReqWorkbench.getState().traceCallChain(p.signature,p.depth);
    const {callChain,error} = useReqWorkbench.getState();
    if (error || !callChain) fail("unavailable","Could not trace the selected signature");
    return callChain;
  }),
  "review.draft": command("trusted",{signature:"string"},async(ctx,p)=>{
    await tab(ctx,"java");
    await useReqWorkbench.getState().generateDraft(p.signature);
    const {draft,error} = useReqWorkbench.getState();
    if (error || !draft) fail("unavailable","Could not generate a local draft");
    return {protocol:draft.protocol,signature:draft.entrySignature,endpoint:draft.endpointOrInterface,path:draft.filePath,line:draft.line,hasHttp:!!draft.httpDraft,hasCurl:!!draft.curlDraft};
  }),
};
