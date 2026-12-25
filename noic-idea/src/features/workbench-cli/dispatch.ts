import { useCoverage } from "@/features/coverage/store";
import { useWindowGroup } from "@/platform/windowGroups";
import { INDEX_TASK_ID, useTasks } from "@/workbench/tasks";
import {useToolWindowLayouts} from "@/workbench/toolwindows/layouts";
import {workspaceCommands} from "./workspace";
import { useBuildRun } from "@/features/build/store";
import { useBuild } from "@/features/build-tools/store";
import { useDebug } from "@/features/debugger/state";
import { useReqWorkbench } from "@/features/req-workbench/store";
import { isLive,useRun } from "@/features/run/store";
import { foldedRanges } from "@codemirror/language";
import { useTabs } from "@/editor/core/controller";
import { documentSynced } from "@/editor/api";
import { actionToggled, allActions, executeActionOrThrow, getAction, isActionEnabled, isActionVisible, type Action } from "@/platform/actions";
import { bindingsFor } from "@/platform/keymap";
import { useContributions, maybeEditorService } from "@/workbench/contributions";
import { toolWindowLayoutSnapshot } from "@/workbench/toolwindows/store";
import { appearanceCommands } from "./appearance";
import { buildCommands } from "./build";
import { debugCommands } from "./debug";
import { editorCommands, editorFor, editorState, visibleEditor } from "./editor";
import { searchCommands } from "./search";
import { commandTemplates,treeCommands } from "./project";
import { gitCommands } from "./git";
import { javaCommands } from "./java";
import { check, CliError, command, fail, rendered, until, page, pagination, validate, type Access, type Command, type Context } from "./protocol";
import { displayPanel, panelInfo, windowCommands } from "./window";

const commands = new Map<string, Command>(Object.entries({
  ...workspaceCommands,...windowCommands,...searchCommands,...treeCommands,...appearanceCommands,...editorCommands,...javaCommands,...buildCommands,...debugCommands,...gitCommands,
}));
// A menu ID with an argument opens the same typed operation, never arbitrary ActionContext.arg.
const canonical=new Map([...commands].map(([id,cmd])=>[cmd,id]));
function adapt(id:string, target:Command, fixed:Record<string,unknown>={}) {
  const schema=Object.fromEntries(Object.entries(target.schema).filter(([key])=>!Object.hasOwn(fixed,key)));
  const bound=command(target.access,schema,(ctx,p)=>target.run({...ctx,params:{...p,...Object.fromEntries(Object.entries(fixed).filter(([,v])=>v!==undefined))}}));
  commands.set(id,bound);
  canonical.set(bound,canonical.get(target)!);
}
for (const [id,kind] of [["build.buildProject","build"],["build.rebuildProject","rebuild"],["build.buildArtifacts","artifacts"]] as const)
  adapt(id,buildCommands["build.compile"],{kind});
adapt("build.compileFile",buildCommands["build.compile"],{kind:"build"});
adapt("maven.generateSources",buildCommands["maven.executeGoal"],{goal:"generate-sources"});
adapt("maven.reload",buildCommands["build.sync"],{tool:"maven"});
adapt("gradle.reload",buildCommands["build.sync"],{tool:"gradle"});
adapt("run.runConfig",buildCommands["build.run"]);
adapt("run.debugConfig",debugCommands["debug.start"]);
adapt("debug.startConfig",debugCommands["debug.start"]);
adapt("debug.forceStepInto",debugCommands["debug.step"],{kind:"into"});
adapt("debug.stepOver",debugCommands["debug.step"],{kind:"over"});
adapt("debug.stepInto",debugCommands["debug.step"],{kind:"into"});
adapt("debug.stepOut",debugCommands["debug.step"],{kind:"out"});
adapt("debug.resume",debugCommands["debug.continue"]);
for (const [id,state] of [["toggleBreakpoint","toggle"],["toggleBreakpointEnabled","toggleEnabled"],["toggleTemporaryBreakpoint","toggleTemporary"],["mcpSetBreakpoint","enabled"]]) adapt("debug."+id,debugCommands["debug.breakpoint"],{state});
adapt("debug.viewBreakpoints",debugCommands["debug.breakpoints"]);
adapt("debug.mcpFlushBreakpoints",debugCommands["debug.flush"]);
adapt("debug.showExecutionPoint",debugCommands["debug.source"],{frame:undefined});
adapt("debug.jumpToSource",debugCommands["debug.source"]);
adapt("debug.showToolWindow",windowCommands["panel.show"],{panel:"debug"});
for(const id of ["debug","debugContext"]) adapt("run."+id,debugCommands["debug.start"]);
for(const id of ["run","runContext"]) adapt("run."+id,buildCommands["java.run"]);
for(const id of ["stop","stopProcess"]) adapt("run."+id,buildCommands["build.stop"]);
for(const id of ["chooseConfig","chooseDebugConfig"]) adapt("run."+id,buildCommands["run.select"]);
adapt("run.reloadConfigs",buildCommands["build.configs"]);
for(const [suffix,mode] of [["closeAllTabs","all"],["closeOtherTabs","others"],["closeTab","one"]]){
  const fixed=mode==="all" ? {mode,session:undefined} : {mode};
  adapt("debug."+suffix,debugCommands["debug.close"],fixed);
  adapt("run."+suffix,buildCommands["run.close"],fixed);
}
for(const tool of ["maven","gradle"]) {
  adapt(tool+".cancelReload",buildCommands["build.cancelSync"],{tool});
  adapt(tool+".analyzeDependencies",buildCommands["project.dependencies"],{tool});
}
for(const lineEnding of ["lf","crLf","cr"]) adapt("file.lineSeparators."+lineEnding,editorCommands["editor.eol"],{lineEnding});
adapt("project.reloadFromDisk",editorCommands["file.reloadFromDisk"]);
adapt("view.notifications",windowCommands["panel.show"],{panel:"notifications"});
adapt("view.backgroundTasks",windowCommands["panel.show"],{panel:"notifications"});
adapt("endpoints.show",windowCommands["panel.show"],{panel:"endpoints"});
adapt("vcs.showShelf",windowCommands["panel.show"],{panel:"commit"});
adapt("vcs.showStashes",gitCommands["git.stashes"]);
adapt("vcs.log.refresh",gitCommands["git.refresh"]);
adapt("code.cleanup",javaCommands["code.cleanupFile"]);
adapt("navigate.methodHierarchy",javaCommands["java.callers"]);
adapt("navigate.relatedSymbol",javaCommands["java.mapper"]);
adapt("file.openFile",editorCommands["editor.open"]);
adapt("editor.gotoLine",editorCommands["editor.select"]);
adapt("navigate.gotoLine",editorCommands["editor.select"]);
adapt("editor.closeTab",editorCommands["editor.close"]);
adapt("file.save",editorCommands["editor.save"]);
adapt("editor.formatDocument",editorCommands["editor.format"]);
adapt("code.reformatFile",editorCommands["editor.format"]);
adapt("code.reformat",editorCommands["editor.format"]);
adapt("project.reformatCode",editorCommands["editor.format"]);
adapt("project.open",editorCommands["editor.open"]);
for(const id of ["navigate.selectInProjectView","project.selectOpenedFile"]) adapt(id,treeCommands["project.reveal"]);
for(const mode of ["project","projectFiles","solution","openFiles","changedFiles","scratches"]) adapt("project.viewMode."+mode,treeCommands["project.view"],{mode});
for(const [id,scope] of [["expandAll","all"],["expandSelected","selection"],["collapseAll","collapse"]]) adapt("project."+id,treeCommands["project.expand"],{scope});
for(const color of ["blue","green","orange","rose","violet","yellow","gray","clearColor"]) adapt("file."+color,treeCommands["project.fileColor"],{color:color==="clearColor" ? "clear" : color});
for(const {id} of commandTemplates) adapt("templates.new."+id,treeCommands["templates.newFromTemplate"],{template:id});
adapt("file.new",treeCommands["project.newFile"]);
adapt("project.newInThisDirectory",treeCommands["project.newFile"]);
adapt("project.findUsages",javaCommands["java.references"]);
adapt("toolwindow.maximize",windowCommands["panel.maximize"]);
adapt("toolwindow.moveMore",windowCommands["panel.move"]);
for(const direction of ["left","right","up","down"]) adapt("toolwindow.resize"+direction.charAt(0).toUpperCase()+direction.slice(1),windowCommands["panel.resize"],{direction,size:undefined});
for(const mode of ["dockPinned","dockUnpinned","undock"]) adapt("toolwindow.viewMode."+mode,windowCommands["panel.mode"],{mode});
for (const slot of ["leftTop","leftBottom","rightTop","rightBottom","bottomLeft","bottomRight","button"]) {
  const id="toolwindow.openIn."+slot;
  adapt(id,windowCommands["panel.openIn"],{slot:slot==="button"?slot:id});
}
adapt("diff.compareWith",gitCommands["diff.compareFiles"]);
adapt("project.compareWith",gitCommands["diff.compareFiles"]);
adapt("diff.nextDifference",gitCommands["diff.next"]);
adapt("diff.prevDifference",gitCommands["diff.previous"]);
adapt("reqWorkbench.show",gitCommands["review.tab"]);
adapt("vcs.stage",gitCommands["git.stage"]);
adapt("vcs.unstage",gitCommands["git.unstage"]);
for(const id of ["openDiff","showDiff","showDiffForLines"]) adapt("vcs."+id,gitCommands["diff.open"]);
adapt("vcs.compareStagedWithHead",gitCommands["diff.open"],{version:"staged",from:undefined,to:undefined});
for(const id of ["compareStagedWithLocal","compareWithStagedVersion"]) adapt("vcs."+id,gitCommands["diff.open"],{version:"unstaged",from:undefined,to:undefined});
for(const id of ["compareWithBranch","compareWithRevision","diffWithWorkingTree","log.changes.compareWithLocal"]) adapt("vcs."+id,gitCommands["diff.open"],{to:undefined,version:undefined});
adapt("vcs.log.compareVersions",gitCommands["diff.open"],{version:undefined});
adapt("vcs.showHistoryForSelection",gitCommands["git.history"]);
for(const [id,tab] of [["showConsole","console"],["showLog","log"],["showHistory","history"],["worktrees","worktrees"]]) adapt("vcs."+id,gitCommands["git.panel"],{tab,revision:undefined,...(tab!=="history" && {path:undefined})});
adapt("project.showHistory",gitCommands["git.panel"],{tab:"history",revision:undefined});
for(const id of ["log.goToRef","showCommit","log.branches.navigate"]) adapt("vcs."+id,gitCommands["git.panel"],{tab:"log",path:undefined});
adapt("vcs.refresh",gitCommands["git.refresh"]);
adapt("vcs.log.changes.jumpToSource",editorCommands["editor.open"]);

adapt("navigate.gotoClass",buildCommands["project.symbols"],{types:true});
adapt("navigate.gotoSymbol",buildCommands["project.symbols"]);
adapt("navigate.gotoFile",buildCommands["project.files"]);
adapt("navigate.declaration",javaCommands["java.definition"]);
adapt("navigate.implementation",javaCommands["java.implementation"]);
adapt("navigate.typeDeclaration",javaCommands["java.typeDefinition"]);
adapt("navigate.callHierarchy",javaCommands["java.callers"]);
adapt("navigate.typeHierarchy",javaCommands["java.supertypes"]);
adapt("code.completion",javaCommands["java.completion"]);
adapt("code.parameterInfo",javaCommands["java.signature"]);
adapt("code.quickDocumentation",javaCommands["java.hover"]);
adapt("code.quickDefinition",javaCommands["java.definition"]);
adapt("code.quickTypeDefinition",javaCommands["java.typeDefinition"]);
adapt("refactor.rename",javaCommands["java.rename"]);
for(const refactoring of ["extractVariable","extractConstant","extractMethod","extractField","extractParameter","inline","changeSignature"]) adapt("refactor."+refactoring,javaCommands["java.applyAction"],{refactoring,kind:undefined});
for(const name of ["code.optimizeImports","code.optimizeImportsFile","project.optimizeImports"]) adapt(name,javaCommands["java.organizeImports"]);
adapt("refactor.thisMenu",javaCommands["java.actions"]);
adapt("code.showIntentions",javaCommands["java.actions"]);
adapt("code.applyQuickFix",javaCommands["java.applyAction"],{kind:"quickfix",refactoring:undefined});
adapt("navigate.fileStructure",javaCommands["java.outline"]);
adapt("find.usages",javaCommands["java.references"]);
adapt("find.showUsages",javaCommands["java.references"]);
adapt("navigate.searchText",searchCommands["find.inPath"]);
adapt("navigate.showBookmarks",searchCommands["navigate.bookmarks"]);
adapt("navigate.toggleBookmark",searchCommands["navigate.bookmark"],{mnemonic:undefined});
adapt("navigate.toggleBookmarkWithMnemonic",searchCommands["navigate.bookmark"]);
for (const mnemonic of "0123456789") {
  adapt("navigate.toggleBookmark"+mnemonic,searchCommands["navigate.bookmark"],{mnemonic});
  adapt("navigate.gotoBookmark"+mnemonic,searchCommands["navigate.bookmarkGo"],{mnemonic,direction:undefined});
}
adapt("navigate.nextBookmark",searchCommands["navigate.bookmarkGo"],{mnemonic:undefined,direction:"next"});
adapt("navigate.prevBookmark",searchCommands["navigate.bookmarkGo"],{mnemonic:undefined,direction:"previous"});
const navigation = new Set([
  "window.maximizeActiveView","editor.nextTab","editor.prevTab","editor.goToLastTab","editor.nextSplitter","editor.prevSplitter",
  "editor.splitRight","editor.splitDown","editor.unsplit","editor.unsplitAll","editor.swapSplitter","editor.changeSplitOrientation",
  "editor.focusLeftSplitter","editor.focusRightSplitter","editor.focusUpperSplitter","editor.focusLowerSplitter",
  "editor.focusFirstSplitter","editor.focusLastSplitter","editor.focusPreviousSplitter","editor.rotateSplitsForward","editor.rotateSplitsBackward",
  "code.foldAll","code.unfoldAll","code.foldToggle","code.fold","code.unfold","code.extendSelection","code.shrinkSelection",
  "code.collapseRecursively","code.expandRecursively","code.collapseDocComments","code.expandDocComments","editor.matchBrace",
  "toolwindow.hideActive","toolwindow.hideAll","toolwindow.hideSide","toolwindow.toggleBottom","toolwindow.toggleLeft","toolwindow.toggleRight",
]);
const layoutCommands=new Set([
  "editor.closeAllButPinned","editor.closeAllTabs","editor.closeOtherTabs","editor.closeReadOnlyTabs",
  "editor.closeTabsToLeft","editor.closeTabsToRight","editor.closeUnmodifiedTabs","editor.pinTab",
  "editor.equalizeSplits","editor.maximizeInSplit","editor.maximizeSplitHeight","editor.maximizeSplitWidth",
  "editor.moveSplitterBottom","editor.moveSplitterLeft","editor.moveSplitterRight","editor.moveSplitterTop",
  "editor.moveToOppositeGroup","editor.openInOppositeGroup","editor.splitAndMoveDown","editor.splitAndMoveRight",
  ...Array.from({length:9},(_,i)=>"editor.goToTab"+(i+1)),
]);
const zoomCommands=/^editor\.(?:increase|decrease|reset)FontSize(?:All)?$/;
const toggles = /^(?:editor\.toggle(?:LineNumbers|IndentGuides|StickyLines|Whitespaces|Breadcrumbs|CodeVision|InlayHints|SoftWrap|ColumnSelection|RenderedDocs|InsertState|StickySelection|LocalGutterIcons|LocalIndentGuides|LocalLineNumbers|LocalWhitespaces|RainbowBrackets|RenderedDocsForAll|SemanticHighlighting)|editor\.encodings\.toggleNativeToAscii|find\.scrollToResults|perf\.toggleMemoryIndicator|(?:gradle|maven)\.toggle(?:Offline|BasicPhasesOnly|SkipTests)|project\.(?:option|sortBy)\.[a-zA-Z]+|view\.(?:togglePresentationAssistant|toggleCompactMode|toggleStatusBar|toggleToolbar|toggleToolWindowBars|navigationBarTop|navigationBarStatusBar|navigationBarHidden)|run\.toggle(?:NavigateWithSingleClick|SelectFirstFailedTest|TestDurations|TrackRunningTest)|vcs\.(?:log\.(?:changes\.(?:diffPreview|groupByDirectory|showOnlyAffected)|showBranches)|toggle(?:IgnoredFiles|Amend|CommitAllWhenNothingStaged|StagedRepositories))|db\.toggle(?:AlternateRowColors|InEditorResults)|debug\.muteBreakpoints|file\.togglePowerSave|vim\.toggle)$/;

function tabSnapshot(){
  const {layout,activePane,panes}=useTabs.getState();
  return {layout,activePane,tabs:Object.values(panes).map(({id,active,tabs})=>({pane:id,active,items:tabs.map(t=>({id:t.id,pinned:t.pinned,preview:t.preview,kind:t.input.kind}))}))};
}

function snapshot() {
  const view=visibleEditor()?.view;
  return { ...editorState(), tabLayout:tabSnapshot(), font:view && getComputedStyle(view.contentDOM).fontSize, selection:view?.state.selection.toJSON(), folds:view && foldedRanges(view.state).size,
    scrollX:view?.scrollDOM.scrollLeft,scrollY:view?.scrollDOM.scrollTop,
    panes:[...document.querySelectorAll<HTMLElement>("[data-pane-id]")].filter(n=>n.offsetWidth).map(n=>({id:n.dataset.paneId,x:n.offsetLeft,y:n.offsetTop,width:n.clientWidth,height:n.clientHeight})),
    layout:toolWindowLayoutSnapshot().visible };
}
function adapter(action:Action): Command|undefined {
  const {id,textCommand} = action;
  const direct = commands.get(id);
  if (direct) return direct;
  if (action.verbatim) return;
  if (textCommand) return command(textCommand.writes ? "edit" : "trusted",{path:"string"},async(ctx,{path})=>{
    const h=await editorFor(ctx,path);
    if(textCommand.writes && (h.view.state.readOnly || h.ctx.readOnly || h.ctx.virtual)) fail("forbidden","Read-only editor");
    const before=h.view.state;
    const {scrollLeft,scrollTop}=h.view.scrollDOM;
    const previousToggled=actionToggled(action);
    const result=await textCommand.execute(h.view);
    await h.view.state.facet(documentSynced)?.();
    if (visibleEditor()!==h) fail("target_changed","Editor changed");
    const after=h.view.state;
    const toggled=actionToggled(action);
    if (id.startsWith("editor.scroll")) {
      let measured=false;
      await until(ctx,wake=>{const raf=requestAnimationFrame(()=>{measured=true;wake();});return ()=>cancelAnimationFrame(raf);},()=>measured?true:undefined);
    }
    const changed=!after.doc.eq(before.doc) || !before.selection.eq(after.selection) || previousToggled!==toggled || foldedRanges(before)!==foldedRanges(after) || scrollLeft!==h.view.scrollDOM.scrollLeft || scrollTop!==h.view.scrollDOM.scrollTop;
    if (!changed) fail("unavailable",result===false?"No change at the selected position":"No observable change in the selected editor");
    return {...snapshot(),changed,toggled};
  });
  const panel=id.startsWith("toolwindow.") ? id.slice(11) : "";
  if (panel && useContributions.getState().toolWindows.has(panel)) return command("window",{},ctx=>displayPanel(ctx,panel));
  if (toggles.test(id) && action.toggled) return command(id.startsWith("debug.") ? "debug" : /^maven\.|^gradle\./.test(id) ? "build" : "window",{},async()=>{
    const before=actionToggled(action);
    await executeActionOrThrow(id);
    const state=actionToggled(action);
    if (before===state && !(state && /^(?:project\.sortBy|view\.navigationBar)/.test(id))) fail("not_applied","Toggle did not change");
    return {previous:before,state};
  });
  if (navigation.has(id) || layoutCommands.has(id) || zoomCommands.test(id) || id==="editor.resizeSplit") {
    const resize = id==="editor.resizeSplit";
    return command("trusted",resize ? {axis:"string",delta:"signed"} as const : {},async(ctx)=>{
      if (resize && (!["row","column"].includes(String(ctx.params.axis)) || !ctx.params.delta || Math.abs(Number(ctx.params.delta))>2000)) fail("invalid_arguments","Expected row/column and nonzero delta in [-2000,2000]");
      const service=maybeEditorService();
      if (/^editor\.(?:close|unsplit)/.test(id) && (service?.dirtyDocumentIds?.().length || service?.dirtyCustomDocumentCount?.())) fail("confirmation_required","Resolve pending edits before closing tabs");
      const before=JSON.stringify(snapshot());
      await executeActionOrThrow(id,resize ? ctx.params : undefined);
      const current=()=>{const after=snapshot();return before!==JSON.stringify(after) ? after : undefined;};
      const changed=current();
      if (changed) return changed;
      if (zoomCommands.test(id) || /(?:resize|equalize|maximize|moveSplitter)/i.test(id)) return rendered(ctx,current);
      fail("not_applied","No observable change to the editor or layout");
    });
  }
}
function exception(action:Action|undefined) {
  if (action?.verbatim || /^plugin[:.]/.test(action?.id ?? "")) return "external_plugin";
  if (/auth|ssh|signIn|login|deploy|publish|push|pull|fetch|clone|credential|password|token|github\.|remote\.|^tools\.install$|^java\.downloadJdk$|^p4\.login$/i.test(action?.id ?? "")) return "human_authorization";
  if (/dialog|chooser|popup|colorPicker|screen|dictation|clipboard|copy|paste|cutLine|killToWord|^edit\.cut$|mouseDrag|preview|^app\.(?:quit|restart|about|whatsNew)|^window\.|^view\.(?:toggleZenMode|quickSwitchScheme)$|^toolbar\.customize$|^runAnything\.show$|^navigate\.(?:findAction|searchEverywhere|switcher|switcherBack|navigationBar)$|^settings\.|^file\.(?:settings|projectStructure|newProject|openProject|saveAs|exportSettings|importSettings|editColors)$/i.test(action?.id ?? "")) return "interactive";
  return "no_verified_adapter";
}
const needsRun = new Set(["debug.start","maven.executeGoal","gradle.executeTask"]);
function unavailableReason(ctx:Context,method:string,access:Access) {
  try {
    check(ctx,access);
    if(needsRun.has(method)) check(ctx,"run");
  } catch (e) { if(e instanceof CliError) return e.code; throw e; }
  if(/^window\.(?:previousTab|nextTab|reorderTabs|selectTab|setTabColor)$/.test(method)) {
    const tabs=useWindowGroup.getState().tabs;
    if(tabs.length<2) return "not_grouped";
    if(tabs.some(tab=>tab.remoteHost || !tab.root)) return "local_group_required";
  }
  if(method==="layout.saveCurrent" && !useToolWindowLayouts.getState().active) return "no_active_layout";
  if(method.startsWith("debug.")) {
    const sessions=Object.values(useDebug.getState().sessions);
    if(/^debug\.(?:step|continue|scopes|variables|stack|source|select|targets|smartStepInto|forceStepOver|runToCursor|forceRunToCursor)$/.test(method)&& !sessions.some(s=>s.status==="paused")) return "no_paused_session";
    if(method==="debug.pause" && !sessions.some(s=>s.status==="running")) return "no_running_session";
    if(method==="debug.close" && !sessions.some(s=>s.status==="terminated")) return "no_ended_session";
    if(/^debug\.(?:stop|threads|wait|dumpThreads|memory\.refresh|reloadChangedClasses)$/.test(method) && !sessions.some(s=>s.status!=="terminated")) return "no_live_session";
    if(method==="debug.pinTab" && !sessions.length) return "no_session";
  }
  if((method==="build.stop" || method==="run.dumpThreads") && !useRun.getState().sessions.some(isLive)) return "no_live_run";
  if(method==="run.close" && !useRun.getState().sessions.some(s=>!isLive(s))) return "no_ended_run";
  if(method==="run.pinTab" && !useRun.getState().sessions.length) return "no_run";
  if(method==="build.cancel" && useBuildRun.getState().status!=="running") return "no_build";
  if(method==="build.cancelSync" && !Object.values(useBuild.getState().syncing).some(Boolean)) return "no_import";
  if(method==="workbench.pauseIndexing" && !useTasks.getState().tasks.some(t=>t.id===INDEX_TASK_ID && !t.done && t.scan && !t.scan.paused)) return "not_indexing";
  if(method==="workbench.resumeIndexing" && !useTasks.getState().tasks.some(t=>t.id===INDEX_TASK_ID && !t.done && t.scan?.paused)) return "not_paused";
  if(method==="coverage.show" && !useCoverage.getState().suites.length) return "no_coverage";
  if(method==="coverage.hide" && !useCoverage.getState().visible) return "coverage_hidden";
  if(method.startsWith("review.")) {
    const overview=useReqWorkbench.getState().overview;
    if(overview && !overview.diffs.some(d=>d.baseInfo.repoRoot===ctx.project)) return "outside_requirement";
  }
  return null;
}
function details(ctx:Context,id:string,action=getAction(id)) {
  const cmd = action ? adapter(action) : commands.get(id);
  if (!cmd && !action) fail("unknown_action","No such action");
  const enabled = action ? isActionEnabled(action) : true;
  const visible = action ? isActionVisible(action) : true;
  const native = !!action && !action.textCommand && !commands.has(id);
  const panel = id.startsWith("toolwindow.") && useContributions.getState().toolWindows.has(id.slice(11)) ? panelInfo(id.slice(11),ctx) : null;
  const method=cmd ? canonical.get(cmd) ?? id : id;
  const blocked = !cmd ? exception(action) : unavailableReason(ctx,method,cmd.access) ??
    (native && (!enabled || !visible) ? "disabled" : panel && !panel.available ? "panel_unavailable" : null);
  return { id, method, title:action?.title ?? id, category:action?.category ?? id.split(".")[0], shortcuts:action ? bindingsFor(id) : [],
    registeredInUI:!!action, enabled,visible,toggled:actionToggled(action), params:cmd?.schema ?? null, permission:cmd?.access ?? null,
    programmable:!!cmd, available:!blocked,unavailableBecause:blocked,alsoRequires:needsRun.has(method)?["run"]:[],
    exception:cmd ? null : exception(action) };
}
function catalogue(ctx:Context) {
  const ui=allActions();
  const ids=new Set(ui.map(a=>a.id));
  const list=ui.map(action=>details(ctx,action.id,action));
  const counts={registered:ui.length,programmable:0,available:0,exceptions:{} as Record<string,number>};
  for (const d of list) {
    if (d.programmable) counts.programmable++;
    if (d.available) counts.available++;
    if (d.exception) counts.exceptions[d.exception]=(counts.exceptions[d.exception] ?? 0)+1;
  }
  for (const id of commands.keys()) if (!ids.has(id)) list.push(details(ctx,id));
  return {list,coverage:{...counts,additional:list.length-counts.registered}};
}

export async function dispatch(ctx:Context) {
  check(ctx);
  if (ctx.method === "action.list") {
    const p=validate({...pagination,prefix:"string?",available:"boolean?",programmable:"boolean?"},ctx.params);
    const {list,coverage}=catalogue(ctx);
    const rows=list.filter(d=>(!p.prefix || d.id.startsWith(p.prefix)) && (p.available===undefined || p.available===d.available) && (p.programmable===undefined || p.programmable===d.programmable));
    return {coverage,...page(rows,p.offset,p.limit)};
  }
  if (ctx.method === "action.describe") return details(ctx,validate({id:"string"},ctx.params).id);
  let id=ctx.method;
  if (ctx.method === "action.run") {
    const {id:action,...params}=ctx.params;
    if (typeof action!=="string") fail("invalid_arguments","An action ID is required");
    id=action;ctx={...ctx,params};
  }
  const action=getAction(id);
  const cmd=action ? adapter(action) : commands.get(id);
  if (!cmd) {
    if (!action) fail("unknown_action","No such action");
    fail("forbidden",`This action requires the IDE: ${exception(action)}`);
  }
  if (action && !commands.has(id) && !action.textCommand && (!isActionVisible(action) || !isActionEnabled(action)))
    fail("unavailable","The action is disabled in this window");
  return cmd.run(ctx);
}
