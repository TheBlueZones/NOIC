import {mavenGoalConfig,gradleTaskConfig} from "@/features/build-tools/model";
import {executeActionOrThrow} from "@/platform/actions";
import { startBuild, startCompileFile, stopBuild, useBuildRun } from "@/features/build/store";
import { cancelSync, syncTool, useBuild } from "@/features/build-tools/store";
import { applicationConfig, junitRunnerConfig, jvmTestConfig, runsJunitInIde } from "@/features/run/application";
import { testConfigFor } from "@/features/run/context";
import { runJvmToken } from "@/features/run/gradleRun";
import { isJvmRun } from "@/features/run/threadDump/actions";
import { closeSessionTab, isLive, loadConfigs, pinSession, runtime, selectConfig, startRun, stopSession, useRun, type RunSession } from "@/features/run/store";
import { call, commands, type BuildModel, type RunConfig } from "@/platform/ipc";
import { useProject } from "@/platform/project";
import { useTasks } from "@/workbench/tasks";
import { cancellable, check, command, fail, page, pagination, until, type Context } from "./protocol";

function describeModel(model: BuildModel) {
  return {
    maven: model.maven && { syncedAt:model.maven.syncedAt, stale:model.maven.stale, failed:!!model.maven.syncError,
      modules:model.maven.projects.map(p=>({pom:p.pom,dir:p.dir,group:p.groupId,artifact:p.artifactId,version:p.version,java:p.javaVersion,packaging:p.packaging,modules:p.modules,dependencies:p.dependencies.length})) },
    gradle: (model.gradle ?? []).map(g=>({dir:g.dir,java:g.javaVersion,syncedAt:g.syncedAt,stale:g.stale,failed:!!g.syncError,
      modules:g.projects.map(p=>({path:p.path,dir:p.dir,name:p.name,buildFile:p.buildFile,tasks:p.tasks.length,configurations:p.resolvableConfigurations,tests:p.testTasks?.map(t=>t.name)}))})),
  };
}
const model = async () => describeModel(await call(commands.buildModel()));
const className = /^[$_\p{ID_Start}][$_\p{ID_Continue}]*(?:\.[$_\p{ID_Start}][$_\p{ID_Continue}]*)*$/u;
export const javaTarget = {path:"string", className:"string", method:"string?", spring:"boolean?"} as const;
export interface JavaTarget {path:string;className:string;method?:string;spring?:boolean}
export async function configFor(ctx: Context, p: JavaTarget, test: boolean): Promise<RunConfig> {
  if (!className.test(p.className) || (p.method && (!test || !className.test(p.method) || p.method.includes("."))))
    fail("invalid_arguments","Expected a qualified Java class and optional test method name");
  const rel = p.path.slice(ctx.project!.length+1);
  if (!rel.endsWith(`${p.className.replaceAll(".","/")}.java`)) fail("invalid_arguments","Class does not match the selected Java source path");
  if (!useRun.getState().loaded) await loadConfigs();
  check(ctx);
  const {configs} = useRun.getState();
  if (!test) return applicationConfig(p,rel,configs);
  const content = await call(commands.fsReadText(p.path));
  check(ctx);
  const safe = configs.filter(c=>c.detected && !c.target && !c.beforeLaunch?.length);
  const base = testConfigFor(rel,safe,undefined,content);
  if (base && !runsJunitInIde(base,content)) {
    const narrowed=jvmTestConfig(base,p.className,p.method);
    if (narrowed) return narrowed;
  }
  return junitRunnerConfig(p.className,p.method,rel,configs);
}
function describeRun(run:RunSession) {
  return {session:run.id, config:run.config.id, kind:run.config.kind, status:run.status, exitCode:run.exitCode,
    pinned:!!run.pinned, stopped:!!run.stopped, tests:runtime(run.id)?.tests?.counts() ?? null};
}
export async function run(ctx:Context,config:RunConfig, wait=true) {
  check(ctx,"run");
  if (useRun.getState().sessions.some(s=>s.config.id === config.id && isLive(s))) fail("busy","This configuration is already running");
  const started = await startRun(config,undefined,undefined,{show:false});
  if (!started) fail("not_applied","Run was cancelled or failed to start");
  const result = await until(ctx,useRun.subscribe,()=>{
    const current = useRun.getState().sessions.find(s=>s.id === started.id);
    if (!current) fail("target_changed","Run tab was closed");
    if (!isLive(current) || (!wait && current.status === "running" && current.runId !== null)) return describeRun(current);
  });
  if (result.status === "failed" || result.stopped || result.tests?.failed || (result.exitCode !== null && result.exitCode !== 0))
    fail("run_failed","Run did not complete successfully",result);
  if (config.isTest && wait && !result.tests?.total) fail("no_tests","No test results were received",result);
  return result;
}
async function compile(ctx:Context,kind:string,path?:string,module=false) {
  if (kind !== "build" && kind !== "rebuild" && kind !== "artifacts") fail("invalid_arguments","kind: build, rebuild or artifacts");
  if (!module && path && (kind !== "build" || !path.endsWith(".java"))) fail("invalid_arguments","Only a Java source can be compiled individually");
  if (useBuildRun.getState().status === "running") fail("busy","Build in progress");
  const started = path && !module ? startCompileFile(path,false) : startBuild(kind,path ?? null,false);
  const id = useBuildRun.getState().request;
  const abort = () => { if (id && useBuildRun.getState().request === id) stopBuild(); };
  ctx.signal.addEventListener("abort",abort,{once:true});
  try {
    const result = await started;
    if (!result) fail("not_applied","Build was cancelled or failed to start");
    const {system,success,errors,warnings,durationMs} = result;
    const receipt = {system,success,errors,warnings,durationMs,path,module,issues:result.messages.filter(m=>m.path).slice(0,30).map(({path,code,severity,range})=>({path,code,severity,range}))};
    if (!success) fail("build_failed","Compilation failed; inspect the Build window",receipt);
    return receipt;
  } finally {ctx.signal.removeEventListener("abort",abort);}
}

const goals=["validate","generate-sources","process-resources","compile","test-compile","test","package","verify"];
const tasks=new Set(["classes","compileJava","processResources","testClasses","compileTestJava","jar","test","check","build","assemble"]);
function gradleCandidates(build:BuildModel,module?:string,buildDir?:string){
  return (build.gradle ?? []).filter(g=>!buildDir || buildDir===g.dir)
    .flatMap(g=>g.projects.filter(p=>!module || [p.path,p.name,p.dir].includes(module)).map(p=>({g,p})));
}
function targetChoice<T>(matches:T[]){
  if(matches.length>1) fail("ambiguous_target","Choose a module and optional buildDir from project.modules");
  return matches[0] ?? fail("no_target","No matching imported module");
}
function treeExpansion(tool:"maven"|"gradle",expand:boolean) {
  return command("trusted",{},async ctx=>{
    const {root,model,expanded}=useBuild.getState();
    if(root!==ctx.project || !(tool==="maven" ? model?.maven?.projects.length : model?.gradle?.length)) fail("unavailable","Import this build first");
    const before=expanded[tool].size;
    await executeActionOrThrow(tool+(expand?".expandAll":".collapseAll"));
    const after=useBuild.getState().expanded[tool].size;
    if(expand!==!!after) fail("not_applied","Tree expansion did not change");
    return {tool,before,expanded:after};
  });
}
const buildTools={
  "build.targets":command("trusted",{},async()=>{
    const model=await call(commands.buildModel());
    return {maven:model.maven?.projects.map(p=>({module:p.pom,artifact:p.artifactId,goals}))??[],
      gradle:gradleCandidates(model).map(({p,g})=>({buildDir:g.dir,module:p.path,tasks:p.tasks.filter(t=>tasks.has(t.name)).map(t=>t.name)}))};
  }),
  "maven.executeGoal":command("build",{module:"string?",goal:"string"},async(ctx,p)=>{
    check(ctx,"run");
    if(!goals.includes(p.goal)) fail("invalid_arguments","Select a lifecycle phase from build.targets");
    const {model,root,settings}=useBuild.getState();
    if(root!==ctx.project || !model?.maven || model.maven.stale || model.maven.syncError) fail("not_ready","Import this Maven build first");
    const project=targetChoice(model.maven.projects.filter(m=>p.module ? [m.dir,m.artifactId,m.pom].includes(p.module) : !m.aggregated));
    const config=mavenGoalConfig(project,[p.goal],model.maven,settings.maven);
    const result=await run(ctx,config);
    if(p.goal==="generate-sources") {
      check(ctx,"build");
      await syncTool("maven");
      if(useBuild.getState().error) fail("sync_failed","Generated files could not be resynchronized");
    }
    return {module:project.pom,goal:p.goal,...result};
  }),
  "gradle.executeTask":command("build",{module:"string",buildDir:"string?",task:"string"},async(ctx,p)=>{
    check(ctx,"run");
    if(!tasks.has(p.task)) fail("invalid_arguments","Select a local build task from build.targets");
    const {model,root,settings}=useBuild.getState();
    if(root!==ctx.project || !model?.gradle?.length) fail("not_ready","Import this Gradle build first");
    const match=targetChoice(gradleCandidates(model,p.module,p.buildDir));
    if(match.g.stale || match.g.syncError) fail("not_ready","Synchronize the selected Gradle build");
    if(!match.p.tasks.some(task=>task.name===p.task)) fail("no_target","Task absent from this module");
    return {module:match.p.path,task:p.task,...await run(ctx,gradleTaskConfig(match.g,match.p,[p.task],settings.gradle))};
  }),
  "maven.expandAll":treeExpansion("maven",true),
  "maven.collapseAll":treeExpansion("maven",false),
  "gradle.expandAll":treeExpansion("gradle",true),
  "gradle.collapseAll":treeExpansion("gradle",false),
};

export const buildCommands = {
  ...buildTools,
  "project.info": command("window",{},ctx=>{
    const p = useProject.getState().project;
    return {window:ctx.window, trusted:ctx.trusted, grants:ctx.grants, project:p && {name:p.name, root:p.root, displayName:p.displayName,isGit:p.isGit}};
  }),
  "project.index": command("project",{wait:"boolean?"},async(ctx,{wait})=>{
    const initial=await call(commands.indexStatus());
    if (!wait || !initial.indexing) return initial;
    await until(ctx,useTasks.subscribe,()=>useTasks.getState().indexing ? undefined : true);
    const status=await call(commands.indexStatus());
    if (status.indexing) fail("not_ready","A new indexing task started",status);
    return status;
  }),
  "project.files": command("trusted",{query:"string",limit:"positive?"},async(_,{query,limit=100})=>{
    if (limit>500) fail("invalid_arguments","limit must be 1..500");
    const files=await call(commands.findFiles(query,limit));
    return {provider:"file-index",files:files.map(f=>f.path),truncated:files.length===limit};
  }),
  "project.symbols": command("trusted",{query:"string",types:"boolean?",limit:"positive?"},async(_,{query,types,limit=100})=>{
    if (limit>500) fail("invalid_arguments","limit must be 1..500");
    const result=await call(commands.findSymbols(query,types?"types":"all",limit));
    return {provider:"symbol-index",items:result.map(({name,kind,container,path,range,definition})=>({name,kind,container,path,line:range.start.line+1,column:range.start.col+1,definition})),truncated:result.length===limit};
  }),
  "project.modules": command("trusted",{},model),
  "project.dependencies": command("trusted",{tool:"string?",module:"string?",buildDir:"string?",configuration:"string?",...pagination},async(ctx,{tool,module,buildDir,configuration,offset,limit})=>{
    if (tool && !["maven","gradle"].includes(tool)) fail("invalid_arguments","tool: maven or gradle");
    const build = await call(commands.buildModel());
    if (tool === "gradle" || (!tool && !build.maven && build.gradle?.length)) {
      check(ctx,"build");
      const {g,p}=targetChoice(gradleCandidates(build,module,buildDir));
      const configs=p.resolvableConfigurations??[];
      if (g.stale || !configs.length) fail("not_ready","Run build sync for this Gradle project first");
      const config=configuration ?? (configs.includes("runtimeClasspath") ? "runtimeClasspath" : configs[0]!);
      if (!configs.includes(config)) fail("invalid_arguments","Unknown resolvable configuration");
      const offline=useBuild.getState().settings.gradle.offline;
      const deps=await cancellable(ctx,id=>call(commands.gradleDependencies(p.path,config,offline,id,g.dir)));
      return {tool:"gradle",module:p.path,configuration:config,...page(deps,offset,limit)};
    }
    if (configuration || buildDir) fail("invalid_arguments","configuration and buildDir are Gradle-only");
    const projects=build.maven?.projects.filter(p=>!module || p.dir===module || p.artifactId===module) ?? [];
    if (!projects.length) fail("no_target","No matching imported Maven module");
    return {tool:"maven",...page(projects.flatMap(p=>p.dependencies.map(d=>({module:p.dir,group:d.groupId,artifact:d.artifactId,version:d.version,scope:d.scope,transitive:d.children.length}))),offset,limit)};
  }),
  "build.status": command("project",{},()=>{
    const {kind,status,request} = useBuildRun.getState();
    return {kind,status,request,syncing:Object.entries(useBuild.getState().syncing).filter(([,v])=>v).map(([k])=>k)};
  }),
  "build.sync": command("build",{tool:"string"},async(ctx,{tool})=>{
    if (tool !== "maven" && tool !== "gradle") fail("invalid_arguments","tool: maven or gradle");
    if (useBuild.getState().root !== ctx.project) fail("not_ready","Build model is opening");
    if (!useBuild.getState().syncing[tool]) await syncTool(tool);
    await until(ctx,useBuild.subscribe,()=>useBuild.getState().syncing[tool] ? undefined : true);
    const next = await model();
    const done = tool === "maven" ? next.maven?.syncedAt && !next.maven.failed : next.gradle.length && next.gradle.every(g=>g.syncedAt && !g.failed);
    if (!done || useBuild.getState().error) fail("sync_failed","No successful import result",next);
    return next;
  }),
  "build.cancelSync":command("build",{tool:"string"},async(ctx,{tool})=>{
    if(tool!=="maven" && tool!=="gradle") fail("invalid_arguments","tool: maven or gradle");
    const request=useBuild.getState().syncing[tool]?.request;
    if (!request) fail("unavailable","No import running");
    cancelSync(tool);
    return until(ctx,useBuild.subscribe,()=>useBuild.getState().syncing[tool]?.request===request ? undefined : {tool,finished:request});
  }),
  "build.cancel":command("build",{},async(ctx)=>{
    const {status,request}=useBuildRun.getState();
    if(status!=="running" || !request) fail("unavailable","No build running");
    stopBuild();
    return until(ctx,useBuildRun.subscribe,()=>{
      const next=useBuildRun.getState();
      if(next.request!==request || next.status!=="running") return {request,status:next.request===request ? next.status : "finished"};
    });
  }),
  "build.buildModule":command("build",{path:"string"},(ctx,p)=>compile(ctx,"build",p.path,true)),
  "build.compile": command("build",{kind:"string?",path:"string?"},(ctx,p)=>compile(ctx,p.kind ?? "build",p.path)),
  "build.configs": command("trusted",{},async()=>{
    await loadConfigs();
    return useRun.getState().configs.map(c=>({config:c.id,name:c.name,kind:c.kind,module:c.module,test:c.isTest,detected:c.detected}));
  }),
  "run.select":command("trusted",{config:"string"},async(_,{config})=>{
    await loadConfigs();
    if (!useRun.getState().configs.some(c=>c.id===config)) fail("no_target","Unknown configuration");
    selectConfig(config);
    if (useRun.getState().selectedId!==config) fail("not_applied","Configuration not selected");
    return {config};
  }),
  "run.pinTab":command("run",{session:"string",pinned:"boolean"},(_,{session,pinned})=>{
    const current=()=>useRun.getState().sessions.find(s=>s.id===session) ?? fail("no_target","Unknown session");
    current();
    pinSession(session,pinned);
    if (!!current().pinned!==pinned) fail("not_applied","Pin was not set");
    return describeRun(current());
  }),
  "run.close":command("run",{session:"string?",mode:"string"},async(ctx,{session,mode})=>{
    if(!["one","others","all"].includes(mode) || (mode!=="all" && !useRun.getState().sessions.some(t=>t.id===session))) fail("invalid_arguments","Use one, others or all and identify the session");
    const selected=useRun.getState().sessions.filter(s=>mode==="one" ? s.id===session : !s.pinned && (mode==="all" || s.id!==session));
    if (!selected.length) fail("no_target","No tab to close");
    if(selected.some(t=>isLive(t) || !["maven","gradle","spring-boot","application","junit"].includes(t.config.kind))) fail("confirmation_required","Stop active sessions or close external tabs manually");
    for (const s of selected) {
      check(ctx,"run");
      if (useRun.getState().sessions.find(t=>t.id===s.id)!==s || !await closeSessionTab(s.id) || useRun.getState().sessions.some(t=>t.id===s.id)) fail("target_changed","Run session changed");
    }
    return {closed:selected.map(t=>t.id)};
  }),
  "build.run": command("run",{config:"string",wait:"boolean?"},async(ctx,p)=>{
    await loadConfigs();
    const config = useRun.getState().configs.find(c=>c.id===p.config);
    if (!config || !config.detected || !["application","spring-boot","maven","gradle","junit"].includes(config.kind) || config.target || config.beforeLaunch?.length)
      fail("forbidden","Only detected local JVM configurations without custom launch steps can run here");
    return run(ctx,config,p.wait);
  }),
  "build.runs": command("trusted",{},()=>useRun.getState().sessions.map(describeRun)),
  "build.stop": command("run",{session:"string"},async(ctx,{session})=>{
    const current=()=>useRun.getState().sessions.find(s=>s.id===session);
    if (!current()) fail("no_target","No such run");
    await stopSession(session);
    return until(ctx,useRun.subscribe,()=>{ const s=current(); return s && isLive(s) ? undefined : {session,stopped:true}; });
  }),
  "java.run": command("run",{...javaTarget,wait:"boolean?"},async(ctx,p)=>run(ctx,await configFor(ctx,p,false),p.wait)),
  "java.test": command("run",javaTarget,async(ctx,p)=>run(ctx,await configFor(ctx,p,true))),
  "run.dumpThreads": command("run",{session:"string?",...pagination},async(ctx,{session,offset,limit})=>{
    const {sessions,activeSession}=useRun.getState();
    const s=sessions.find(x=>x.id===(session ?? activeSession));
    if(!s || s.status!=="running" || s.runId===null || !isJvmRun(s.config)) fail("unavailable","No live JVM run session");
    const token=runJvmToken(s.config,ctx.project ?? "");
    const result=await call(commands.runJvmThreadDump(s.runId,token));
    if(result.status!=="ready") fail("unavailable","The JVM did not return a thread dump",result.reason);
    const {parseThreadDump}=await import("@/features/run/threadDump/parse");
    const parsed=parseThreadDump(result.dump.text);
    if(!parsed?.threads.length) fail("not_applied","JVM returned no thread frames");
    const rows=page(parsed.threads,offset,limit);
    return {session:s.id,elapsedMs:result.dump.elapsedMs,deadlocks:parsed.deadlocks.length,
      ...rows,items:rows.items.map(t=>({id:t.number,state:t.state,deadlocked:t.deadlocked,daemon:t.daemon,
        frames:t.frames.filter(line=>line.startsWith("at ")).slice(0,20)}))};
  }),
};
