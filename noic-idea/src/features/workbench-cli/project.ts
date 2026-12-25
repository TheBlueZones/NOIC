import { BUILTIN_FILE_TEMPLATES } from "@/features/templates/files/builtins";
import { renderNewFile } from "@/features/templates/files/create";
import { availableFileTemplates, fileTemplates } from "@/features/templates/files/store";
import { toBase64 } from "@/platform/base64";
import { notifyFileOperation } from "@/platform/fileOps";
import { call,commands } from "@/platform/ipc";
import { selectInProjectView } from "@/features/project-tree/actions";
import { setFileColor } from "@/features/project-tree/fileColor";
import { tauriFs } from "@/features/project-tree/fs";
import { VIEW_MODES, collapseAll, currentModel, expandAll, expandSelected, loadDir, modeAvailable, reloadProjectFromDisk, setViewMode, useProjectTree } from "@/features/project-tree/store";
import { FILE_COLOR_NAMES, ownFileColor } from "@/platform/fileColors";
import { relativePath, useProject } from "@/platform/project";
import { editorService } from "@/workbench/contributions";
import { reveal } from "./editor";
import { check, command, fail, until, type Context } from "./protocol";
import { displayPanel } from "./window";

function tree(ctx:Context){
  const state=useProjectTree.getState();
  if(!ctx.project || ctx.project!==state.root) fail("not_ready","The project tree is still opening");
  const node=state.lead && currentModel().byKey.get(state.lead);
  return {mode:state.mode,sort:state.options.sortBy,selected:state.selected.size,expanded:state.expanded.size,
    path:node && (node.path===ctx.project || node.path.startsWith(ctx.project+"/")) ? node.path : null,
    modes:VIEW_MODES.filter(([m])=>modeAvailable(state,m)).map(([id,name])=>({id,name})),options:state.options};
}
function checkName(name:string,folder=false) {
  if(!/^[\p{L}\p{N}_$][\p{L}\p{M}\p{N}_$ .-]{0,127}$/u.test(name) || /[. ]$/.test(name) || name.includes(".."))
    fail("invalid_arguments","Use a single non-hidden file name");
  if(!folder && (!/\.(?:java|md|txt|xml|yaml|yml|json|sql|toml|properties|http)$/.test(name) || /^(?:pom\.xml|settings\.xml|gradle\.properties|application-secrets\..*|.*(?:credential|secret|password|token).*|cli-approvals\.json|project-trust\.json)$/i.test(name)))
    fail("forbidden","Create build definitions, scripts and credential files manually");
}
const templateIds = new Set(["file","java","xml","json","yaml","sql","http","properties","toml","markdown","tomcat-context"]);
export const commandTemplates = BUILTIN_FILE_TEMPLATES.filter(t=>templateIds.has(t.id));
function templateKinds(){
  const offered=availableFileTemplates(fileTemplates());
  return offered.filter(t=>templateIds.has(t.id) && t.kinds.length);
}

function create(folder:boolean) {
  return command("edit",{directory:"string",name:"string"},async(ctx,{directory,name})=>{
    checkName(name,folder);
    if((await tauriFs.readDir(directory)).some(f=>f.name===name)) fail("conflict","Destination already exists");
    const path=directory+"/"+name;
    check(ctx,"edit");
    if(folder) await tauriFs.createDir(path); else await tauriFs.createFile(path);
    const entry=(await tauriFs.readDir(directory)).find(f=>f.path===path);
    if(!entry || entry.kind!==(folder ? "dir" : "file")) fail("not_applied","Destination was not created");
    await loadDir(directory,true);
    return {path,kind:entry.kind,size:entry.size};
  });
}
export const treeCommands={
  "project.tree":command("trusted",{},tree),
  "project.reveal":command("trusted",{path:"string"},async(ctx,{path})=>{
    tree(ctx);
    selectInProjectView(path,false);
    return until(ctx,useProjectTree.subscribe,()=>{
      const state=tree(ctx);
      return state.path===path && state.selected>0 ? state : undefined;
    });
  }),
  "project.view":command("trusted",{mode:"string"},(ctx,{mode})=>{
    tree(ctx);
    const entry=VIEW_MODES.find(([id])=>id===mode);
    if(!entry) fail("invalid_arguments","Unknown built-in tree mode");
    if(!modeAvailable(useProjectTree.getState(),entry[0])) fail("unavailable","This view does not apply to the selected project");
    displayPanel(ctx,"project",true);
    setViewMode(entry[0]);
    const after=tree(ctx);
    if(after.mode!==mode) fail("not_applied","Project view did not change");
    return after;
  }),
  "project.refresh":command("trusted",{},async ctx=>{tree(ctx);await reloadProjectFromDisk();return tree(ctx);}),
  "project.expand":command("trusted",{scope:"string"},async(ctx,{scope})=>{
    const before=tree(ctx);
    displayPanel(ctx,"project",true);
    switch(scope){
      case "all":await expandAll();break;
      case "selection": if(!before.selected) fail("unavailable","Select a tree node");await expandSelected();break;
      case "collapse":collapseAll();break;
      default:fail("invalid_arguments","Use all, selection or collapse");
    }
    const after=tree(ctx);
    return {...after,changed:after.expanded!==before.expanded};
  }),
  "templates.list":command("trusted",{},()=>templateKinds().map(({id,name,extension,kinds})=>({id,name,extension,kinds:kinds.map(({id,label})=>({id,label}))}))),
  "templates.newFromTemplate":command("edit",{directory:"string",template:"string",name:"string",kind:"string?"},async(ctx,p)=>{
    const t=templateKinds().find(t=>t.id===p.template);
    if(!t) fail("unavailable","Select an available local Java or support-file template");
    const kind=p.kind===undefined ? t.kinds[0] : t.kinds.find(k=>k.id===p.kind);
    if(!kind) fail("invalid_arguments","Select a kind from templates.list");
    checkName(p.name,true);
    const {plan,text,caret}=await renderNewFile(t,kind,p.directory,p.name);
    checkName(plan.fileName);
    if(plan.directory!==p.directory || plan.path!==p.directory+"/"+plan.fileName || text.length>1000000)
      fail("forbidden","Use a small file in the selected directory, and create packages separately");
    const existing=await tauriFs.readDir(p.directory);
    if(existing.some(f=>f.name.toLowerCase()===plan.fileName.toLowerCase())) fail("conflict","Destination already exists");
    check(ctx,"edit");
    await call(commands.fsCreateFileBytes(plan.path,toBase64(new TextEncoder().encode(text))));
    notifyFileOperation({kind:"created",paths:[plan.path]});
    const read=await call(commands.fsReadText(plan.path));
    if(read!==text) fail("not_applied","Template bytes could not be verified");
    await loadDir(p.directory,true);
    return {path:plan.path,kind:kind.id,template:t.id,caret,characters:read.length};
  }),
  "project.newFile":create(false),
  "project.newFolder":create(true),
  "project.fileColor":command("edit",{path:"string",color:"string"},async(ctx,{path,color})=>{
    if(color!=="clear" && !FILE_COLOR_NAMES.some(name=>name===color)) fail("invalid_arguments","Use a built-in file color or clear");
    const expected=color==="clear" ? null : color;
    await setFileColor(path,false,expected);
    const actual=ownFileColor(relativePath(ctx.project!,path),false,useProject.getState().settings)?.toLowerCase() ?? null;
    if(actual!==expected) fail("not_applied","File color was not saved");
    return {path,color:actual};
  }),
  "project.openInRightSplit":command("trusted",{path:"string"},async(ctx,{path})=>{
    await editorService().openFile(path,{side:true,focus:false,preview:false});
    return reveal(ctx,path,{line:1});
  }),
};
