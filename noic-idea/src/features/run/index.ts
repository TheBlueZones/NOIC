/**
 * Run configurations, the title bar run widget, the Run tool window (console +
 * test runner) and run/debug/stop actions.
 */
import { registerEditorContribution } from "@/editor/api";
import { executeAction, executeActionOrThrow, getAction, registerActions } from "@/platform/actions";
import { useBuildModel } from "@/platform/buildModel";
import { getContext, setContext, useContextKeys } from "@/platform/context";
import { call, commands, onIdeEvent, type RunConfig } from "@/platform/ipc";
import { projectFolder, useProject } from "@/platform/project";
import { watchSavesForAutoRerun } from "./autoRerun";
import { parseRemoteLocation, projectLocation } from "@/platform/remote";
import { isSameOrInside } from "@/platform/paths";
import { agentRunSettings, onWorkflowSettingsChange } from "@/platform/workflowSettings";
import { showContextMenu, lazyComponent, lazyWhen, type MenuItem } from "@/ui";
import { SERVICES_WINDOW, maybeServicesActionService, menuGroupItems, parsePluginJavaDebug, useDebugRunSessions, notifications, provideRunConfigurationChecks, provideRunConfigurationLookup, provideRunOutput, registerDebugSessionExtension, registerMenuGroup, registerOverlay, registerRunAnythingProvider, registerRunConfigType, registerRunningProcessesProvider, registerServiceProvider, registerServiceSelectionItems, registerTitleItem, registerToolWindow, onRunConfigurationsChanged } from "@/workbench/contributions";
import { chooserJustClosed, ConfigChooserOverlay } from "./ConfigChooser";
import { contextMenuItems, executeContext, modifyContext, prepareMenu, runContextAction } from "./contextRun";
import { runWithExecutor } from "./executors";
import { notifyCwdError, withExpandedCwd } from "./cwdMacros";
import { debugPluginJava, debugWithAgent, jdwpLaunch } from "./javaDebug";
import { attachesToChild, debugAttachingToChild } from "./pluginAttach";
import { RunDialogsOverlay } from "./dialogs";
import { registerExternalTools } from "./externalTools";
import { openImport } from "./importConfigs";
import { watchJetbrainsImportOffer } from "./importOffer";
import { registerRunTabActions } from "./runTabs";
import { RunWidget } from "./RunWidget";
import { runConfigsRunAnything } from "./runAnything";
import { runDirectory } from "./navigate";
import {
  cleanupRemovedProject,
  registerRunServiceActions,
  runServiceProvider,
  runServiceSelection,
  watchServiceRunningCount,
} from "./services";
import { tomcatDebugExtension } from "./TomcatSessionPanel";
import { liveServiceSession, serviceSessions, withoutAttachedDebug } from "./serviceSessions";
import { ServiceImportHost } from "./serviceImport";
import { selectedBuildTarget } from "./buildTarget";
import { configurationChecks } from "./configurationChecks";
import { runBeforeLaunch } from "./beforeLaunch";
import { compoundChildren, createdConfigs } from "./configs";
import { remoteDebugBlocked } from "./remote";
import { isDebugOnly, registerBuiltinTypes, typeForConfig } from "./types";
import { junitType } from "./junitType";
import {
  installBuildTomcatSync,
  listenForApplicationDeactivation,
  showApplicationUpdate,
  updatableSessions,
} from "./applicationUpdate";
import { runGutter } from "./runGutter";
import { markdownCommandGutter } from "./markdownCommands";
import { gradleDelegation } from "./gradleRun";
import { activateStackTrace, useStackTraces } from "./stackTrace";
import { activateThreadDumps } from "./threadDump/actions";
import { clearRuntimeCache } from "./runtimes";
import {
  adoptTemporary,
  applyConsoleSettings,
  CURRENT_FILE,
  currentFileSelected,
  prepareLaunch,
  rescheduleConsoleFlushes,
  setBeforeLaunchRunner,
  loadConfigs,
  failedTests,
  baseConfigOf,
  onRunExited,
  rerunFailed,
  rerunConfig,
  rerunSession,
  resetRuns,
  runningSessions,
  saveUserConfigs,
  dropStaleContextConfigs,
  selectConfig,
  selectedConfig,
  startRun,
  debugSingleInstance,
  startSampleOutput,
  stopSession,
  subscribeOutput,
  trackRecentConfigurations,
  useRun,
  isLive,
} from "./store";
import { rerunFailedConfigs } from "./testing/rerun";
import { TEST_TREE_FOCUS, testTree } from "./testTree";
import { startAgentRun, trimAgentArchive, type AgentRunRequest } from "./agentRuns";
import { selectedTarget } from "./sessionTargets";
import { tx } from "@/platform/i18n";

function trackFailedTestSelection(): () => void {
  let signature = "";
  let generation = 0;
  const update = () => {
    const state = useRun.getState();
    const id =
      (state.activeSession && failedTests(state.activeSession).length ? state.activeSession : null) ??
      [...state.sessions].reverse().find((s) => failedTests(s.id).length > 0)?.id;
    const session = state.sessions.find((s) => s.id === id);
    const base = session && baseConfigOf(session);
    const paths = id ? failedTests(id) : [];
    const next = JSON.stringify([id, session?.status, base, paths]);
    if (next === signature) return;
    signature = next;
    const request = ++generation;
    setContext("run.canRerunFailed", false);
    if (!session || isLive(session) || !base) return;
    const selection = rerunFailedConfigs(base, paths);
    if (selection instanceof Promise) {
      void selection.then((configs) => {
        if (request === generation) setContext("run.canRerunFailed", configs.length > 0);
      });
    } else setContext("run.canRerunFailed", selection.length > 0);
  };
  const stop = useRun.subscribe(update);
  update();
  return () => {
    generation++;
    stop();
    setContext("run.canRerunFailed", false);
  };
}

function hasProject() {
  return !!useProject.getState().project;
}

async function ensureConfigs() {
  if (!useRun.getState().loaded) await loadConfigs();
}

function triggerFocusedServices(ids: readonly string[], options?: { onlyEnabled?: boolean }): boolean {
  const ctx = getContext();
  if (!ctx.toolWindowFocus || ctx.activeToolWindow !== SERVICES_WINDOW) return false;
  return maybeServicesActionService()?.trigger(ids, options) ?? false;
}

async function runSelected(arg?: unknown) {
  if (arg !== "widget" && triggerFocusedServices(["run", "run-all", "start"])) return;
  await ensureConfigs();
  if (currentFileSelected()) return runCurrentFile(false);
  const config = selectedConfig();
  if (!config) {
    useRun.setState({ chooserOpen: true, chooserMode: "run" });
    return;
  }
  // As in IDEA, Run starts another instance of a configuration that allows multiple instances;
  // otherwise it restarts the running one.
  const target = config.allowParallel
    ? null
    : selectedTarget(config.id, useRun.getState().sessions, useDebugRunSessions.getState().sessions, config);
  if (target) {
    target.rerun?.();
    return;
  }
  await startRun(config);
}

async function debugConfig(config: RunConfig, chain: readonly string[] = [], show?: boolean) {
  if (config.kind === "compound") {
    if (!(await prepareLaunch(config, chain, show))) return;
    const children = compoundChildren(config, useRun.getState().configs);
    await Promise.all(children.map((c) => debugConfig(c, [...chain, config.id], show)));
    return;
  }
  if (remoteDebugBlocked(config)) return;
  await debugSingleInstance(config, () => debugLaunch(config, chain, show));
}

async function debugLaunch(config: RunConfig, chain: readonly string[], show?: boolean): Promise<void> {
  try {
    config = await withExpandedCwd(config);
  } catch (e) {
    return notifyCwdError(config, e);
  }
  if (!(await prepareLaunch(config, chain, show))) return;
  const originalConfig = config;
  const typePrepare = typeForConfig(config)?.prepareLaunch;
  let typePrepared = false;
  if (typePrepare && (config.kind.startsWith("plugin:") || typeForConfig(config)?.matches)) {
    try {
      config = await typePrepare(config, { mode: "debug" });
      typePrepared = true;
    } catch (error) {
      notifications().notify({
        group: "run",
        level: "error",
        title: `Cannot run '${config.name}'`,
        body: error instanceof Error ? error.message : String(error),
      });
      return;
    }
  }
  const debugArg = typePrepared
    ? { config, origin: originalConfig, ...(show === false ? { show: false } : {}) }
    : show === false
      ? { config, show: false }
      : config;
  // A plugin configuration declaring a loopback JDWP attach target (API 1.21).
  if (parsePluginJavaDebug(config) && getAction("debug.attach")) {
    await debugPluginJava(config, { origin: originalConfig, show, prepared: true, typePrepared });
    return;
  }
  // A plugin configuration whose debugger attaches to a process the run starts.
  if (attachesToChild(config) && getAction("debug.attach")) {
    await debugAttachingToChild(config, { show, prepared: true, typePrepared });
    return;
  }
  // Remote JVM Debug attaches without launching a process.
  if (isDebugOnly(config) && getAction("debug.startConfig")) {
    await executeAction("debug.startConfig", debugArg);
    return;
  }
  // "Build and run using: Gradle": the JavaExec JVM gets the agent, the debugger attaches to it.
  let delegated: RunConfig | null;
  try {
    delegated = getAction("debug.attach") ? await gradleDelegation(config) : null;
  } catch (error) {
    notifications().notify({
      group: "run",
      level: "error",
      title: `Cannot run '${config.name}'`,
      body: error instanceof Error ? error.message : String(error),
    });
    return;
  }
  if (delegated) {
    await debugWithAgent(delegated, show);
    return;
  }
  // Maven / Gradle: the build tool starts the JVM with a debug agent, the debugger attaches.
  if (jdwpLaunch(config) && getAction("debug.attach")) {
    await debugWithAgent(config, show);
    return;
  }
  if (getAction("debug.startConfig")) {
    await executeAction("debug.startConfig", debugArg);
    return;
  }
  notifications().notify({
    group: "run",
    level: "warning",
    title: "Debugger is not available",
    body: tx`Running '${config.name}' without the debugger.`,
    key: "run-no-debugger",
  });
  await startRun(config, undefined, undefined, { prepared: true, typePrepared, show });
}

async function debugSelected(arg?: unknown) {
  if (arg !== "widget" && triggerFocusedServices(["debug", "debug-all"])) return;
  await ensureConfigs();
  if (currentFileSelected()) return runCurrentFile(true);
  const config = selectedConfig();
  if (!config) {
    useRun.setState({ chooserOpen: true, chooserMode: "debug" });
    return;
  }
  await debugConfig(config);
}

async function runContext(debug: boolean, arg?: unknown) {
  if (!(await runContextAction(debug, arg))) nothingToRun();
}

/** "Current File" stays selected after running the file's context (which adopts a temporary configuration). */
async function runCurrentFile(debug: boolean) {
  await runContext(debug, CURRENT_FILE);
  selectConfig(CURRENT_FILE);
}

function nothingToRun() {
  notifications().notify({
    group: "run",
    level: "info",
    title: "Nothing to run here",
    body: "The active file has no runnable element, test or run configuration.",
    key: "run-context",
  });
}

/**
 * The configuration an action argument names: a config id, a `RunConfig`, or
 * `{ config, temporary: true }` (Maven / Gradle tool windows: becomes a temporary configuration, like IDEA).
 */
function configFromArg(arg: unknown): RunConfig | undefined {
  if (typeof arg === "string") return useRun.getState().configs.find((c) => c.id === arg);
  if (!arg || typeof arg !== "object") return undefined;
  if ("config" in arg) {
    const { config, temporary, saved, select, mavenGoal } = arg as {
      config: RunConfig;
      temporary?: boolean;
      saved?: boolean;
      select?: boolean;
      mavenGoal?: boolean;
    };
    // Maven reruns keep the arguments chosen at launch, including a tool-window goal's profiles.
    if (saved) return rerunConfig({ config });
    // `select: false` (a tool-window goal run): the temporary configuration doesn't become selected.
    return temporary ? adoptTemporary(config, select, mavenGoal) : config;
  }
  return arg as RunConfig;
}

/**
 * Stop. In the Run tool window: its active tab. Elsewhere (the run widget, shortcut, menu, Find
 * Action), like IDEA's Stop: the only stoppable process, or a list of them with Stop All when
 * there are several (under the widget's Stop when it was clicked).
 */
function stopAction(arg?: unknown) {
  const ctx = getContext();
  if (ctx.toolWindowFocus && ctx.activeToolWindow === "debug" && getAction("debug.stop")) {
    void executeAction("debug.stop");
    return;
  }
  if (arg !== "widget" && triggerFocusedServices(["stop", "stop-all"], { onlyEnabled: true })) return;
  const running = runningSessions();
  if (ctx.toolWindowFocus && ctx.activeToolWindow === "run") {
    const active = running.find((s) => s.id === useRun.getState().activeSession);
    if (active) {
      void stopSession(active.id);
      return;
    }
  }
  const debug = useDebugRunSessions.getState().sessions;
  const items = [
    ...withoutAttachedDebug(running, useDebugRunSessions.getState().serviceSessions).map((s): MenuItem => ({
      label: s.config.name,
      verbatim: true,
      icon: "run",
      run: () => void stopSession(s.id),
    })),
    ...menuGroupItems("stopProcess", { paths: [] }),
    // The build running in the Build window (Build Project, a CMake build configuration).
    ...(ctx["build.running"] && getAction("build.stop")
      ? [{ label: "Build", icon: "build-project", run: () => void executeAction("build.stop") }]
      : []),
  ].filter((i): i is MenuItem & { run: () => void } => "run" in i && !!i.run);
  // A Debug launch has no Run process: with nothing else to stop, the title-bar Stop reaches
  // the debug session itself (the Debug window need not be focused).
  if (items.length === 0) {
    if (debug.length === 0) return;
    if (debug.length === 1) {
      debug[0]!.stop();
      return;
    }
    const at = stopMenuAt(arg === "widget");
    showContextMenu(at, [
      { kind: "header", label: "Stop Process" },
      ...debug.map((s): MenuItem => ({ label: s.name, verbatim: true, icon: "debug", run: () => s.stop() })),
    ]);
    return;
  }
  if (items.length === 1) {
    items[0]!.run();
    return;
  }
  const at = stopMenuAt(arg === "widget");
  showContextMenu(at, [
    { kind: "header", label: "Stop Process" },
    ...items,
    { kind: "separator" },
    { label: "Stop All", icon: "stop", danger: true, run: () => items.forEach((i) => i.run()) },
  ]);
}

/** Under the run widget's Stop when it was clicked, else under the configuration chooser. */
function stopMenuAt(fromWidget: boolean) {
  const anchor =
    (fromWidget && document.querySelector("[data-run-stop]")) || document.querySelector("[data-run-chooser]");
  const box = anchor?.getBoundingClientRect();
  return box ? { x: box.left, y: box.bottom + 4 } : { x: window.innerWidth / 2 - 120, y: 44 };
}

/** IDEA's Rerun (⌘R / Ctrl+F5 in Run or Services): restarts the active tab or selected service. */
function rerunActive() {
  if (getContext().activeToolWindow === SERVICES_WINDOW) {
    maybeServicesActionService()?.trigger(["run", "restart-all", "restart"]);
    return;
  }
  const { activeSession, sessions } = useRun.getState();
  const id = activeSession ?? sessions[sessions.length - 1]?.id;
  if (id) rerunSession(id);
}

function useRunningCount(): number | null {
  return useRun((s) => s.sessions.filter(isLive).length || null);
}

const CONFIG_FILES =
  /(?:^|\/)(?:\.openidea\/run(?:\.local)?\.toml|(?:settings|build)\.gradle(?:\.kts)?|pom\.xml)$/;

const RELOAD_DEBOUNCE_MS = 300;
const RELOAD_MAX_WAIT_MS = 1000;
let reloadTimer: ReturnType<typeof setTimeout> | undefined;
let reloadFirstAt: number | undefined;
function scheduleReload() {
  clearTimeout(reloadTimer);
  const now = Date.now();
  reloadFirstAt ??= now;
  const remaining = Math.max(0, RELOAD_MAX_WAIT_MS - (now - reloadFirstAt));
  const delay = Math.min(RELOAD_DEBOUNCE_MS, remaining);
  reloadTimer = setTimeout(() => {
    reloadTimer = undefined;
    reloadFirstAt = undefined;
    void loadConfigs();
  }, delay);
}

const useEditConfigsOpen = () => useRun((s) => s.editorOpen);

export function activate(): () => void {
  const disposers: Array<() => void> = [
    // The performance harness (`perf/`): a console streaming generated output.
    import.meta.env.DEV || import.meta.env.MODE === "perf"
      ? registerActions([
          {
            id: "run.sampleOutput",
            title: "Stream Sample Output",
            category: "Run",
            hidden: true,
            run: async ({ arg }) => {
              const { lines = 20_000, perFrame = 200 } = (arg ?? {}) as { lines?: number; perFrame?: number };
              await startSampleOutput(lines, perFrame);
            },
          },
        ])
      : () => {},
    registerToolWindow({
      id: "run",
      title: "Run",
      icon: "toolwindow-run",
      anchor: "bottom",
      stripe: "onUse",
      sessionContent: true,
      order: 5,
      component: lazyComponent(() => import("./RunView").then((m) => m.RunView)),
      headerContent: lazyComponent(() => import("./RunView").then((m) => m.RunTabs)),
      useBadge: useRunningCount,
    }),
    registerTitleItem({
      id: "run.widget",
      title: "Run Widget",
      icon: "run",
      align: "right",
      priority: 0,
      component: RunWidget,
    }),
    registerRunAnythingProvider(runConfigsRunAnything),
    registerBuiltinTypes(),
    registerRunConfigType(junitType),
    registerRunTabActions(),
    registerOverlay({ id: "run.chooser", component: ConfigChooserOverlay }),
    registerOverlay({
      id: "run.editConfigs",
      component: lazyWhen(useEditConfigsOpen, () => import("./EditConfigsDialog").then((m) => m.EditConfigsOverlay)),
    }),
    registerOverlay({ id: "run.dialogs", component: RunDialogsOverlay }),
    registerOverlay({ id: "run.serviceImport", component: ServiceImportHost }),
    registerOverlay({ id: "run.serviceImport", component: ServiceImportHost }),
    registerServiceProvider(runServiceProvider),
    registerServiceSelectionItems(runServiceSelection),
    registerDebugSessionExtension("tomcat", tomcatDebugExtension),
    registerRunServiceActions(),
    watchServiceRunningCount(),
    registerRunningProcessesProvider({
      id: "run",
      running: () =>
        serviceSessions(useRun.getState().sessions, useDebugRunSessions.getState().serviceSessions)
          .filter(liveServiceSession)
          .map((s) => ({ name: s.config.name })),
      // A closing window asks first, then shows the progress while these shut down; `kill`
      // is the second Stop that SIGKILLs instead of waiting.
      stop: (kill) => {
        // The first call asks to stop; with `kill` the second one reaches the backend while
        // the session is already stopping, which turns it into SIGKILL.
        for (const s of useRun.getState().sessions.filter(isLive)) {
          void stopSession(s.id);
          if (kill) void stopSession(s.id);
        }
        for (const d of useDebugRunSessions.getState().sessions) {
          d.stop();
          if (kill) d.stop();
        }
      },
    }),
    onWorkflowSettingsChange((w) => w.console, applyConsoleSettings),
    registerExternalTools(),
    activateStackTrace(),
    activateThreadDumps(),
    listenForApplicationDeactivation(),
    installBuildTomcatSync(),
    trackRecentConfigurations(),
    trackFailedTestSelection(),
    useDebugRunSessions.subscribe(() => setContext("run.updatableRunning", updatableSessions().length > 0)),
    // A removed workspace member (or a closed project) takes its sessions,
    // temporary configurations and Services groups with it.
    // Only while the same project stays open: closing it tears its runs down separately.
    useProject.subscribe((s, prev) => {
      if (!s.project || s.project.root !== prev.project?.root) return;
      const before = prev.project.workspace?.projects ?? [prev.project.root];
      const after = s.project.workspace?.projects ?? [s.project.root];
      for (const root of before) if (!after.includes(root)) void cleanupRemovedProject(root);
    }),
    registerEditorContribution({ id: "run.targets", order: 55, extensions: runGutter }),
    registerEditorContribution({ id: "run.markdownCommands", order: 58, extensions: markdownCommandGutter }),
    registerMenuGroup({
      id: "run.context",
      menus: ["editor", "projectView", "editorTab"],
      items: contextMenuItems,
      prepare: prepareMenu,
    }),
    registerActions([
      {
        id: "run.updateApplication",
        title: "Update Application",
        category: "Run",
        icon: "refresh",
        when: "run.updatableRunning",
        run: () => showApplicationUpdate(),
      },
      {
        id: "run.run",
        title: "Run",
        category: "Run",
        icon: "run",
        when: "projectOpen",
        run: ({ arg }) => runSelected(arg),
      },
      {
        id: "run.debug",
        title: "Debug",
        category: "Run",
        icon: "debug",
        when: "projectOpen",
        run: ({ arg }) => debugSelected(arg),
      },
      {
        id: "run.runContext",
        title: "Run Context Configuration",
        description: "Run the test or program in the active file",
        category: "Run",
        icon: "run",
        when: "projectOpen",
        keywords: ["run file", "run test"],
        run: ({ arg }) => runContext(false, arg),
      },
      {
        id: "run.debugContext",
        title: "Debug Context Configuration",
        category: "Run",
        icon: "debug",
        when: "projectOpen",
        run: ({ arg }) => runContext(true, arg),
      },
      {
        id: "run.modifyContext",
        title: "Modify Run Configuration…",
        description: "Edit the configuration that would run the context before saving it",
        category: "Run",
        icon: "edit",
        when: "projectOpen",
        run: ({ arg }) => modifyContext(arg),
      },
      {
        id: "run.stop",
        title: "Stop",
        category: "Run",
        icon: "stop",
        when: "projectOpen",
        run: ({ arg }) => stopAction(arg),
      },
      {
        id: "run.stopProcess",
        title: "Stop",
        category: "Run",
        hidden: true,
        run: async ({ arg }) => {
          if (typeof arg !== "number") return;
          const session = useRun.getState().sessions.find((s) => s.runId === arg);
          if (session) await stopSession(session.id);
          else await call(commands.runStop(arg));
        },
      },
      {
        id: "run.rerun",
        title: "Rerun",
        category: "Run",
        icon: "rerun",
        when: "projectOpen && (activeToolWindow == 'run' || activeToolWindow == 'services')",
        run: () => rerunActive(),
      },
      {
        id: "run.chooseConfig",
        title: "Select Run/Debug Configuration…",
        description:
          'Run a configuration (hold Shift to debug); the title bar widget passes "select" to only select one',
        category: "Run",
        when: "projectOpen",
        run: async ({ arg }) => {
          if (useRun.getState().chooserOpen || chooserJustClosed()) {
            useRun.setState({ chooserOpen: false });
            return;
          }
          await ensureConfigs();
          useRun.setState({ chooserOpen: true, chooserMode: arg === "select" ? "select" : "run" });
        },
      },
      {
        id: "run.chooseDebugConfig",
        title: "Debug…",
        description: "Choose a run/debug configuration and debug it",
        category: "Run",
        keywords: ["choose and debug configuration"],
        when: "projectOpen",
        run: async () => {
          if (useRun.getState().chooserOpen || chooserJustClosed()) {
            useRun.setState({ chooserOpen: false });
            return;
          }
          await ensureConfigs();
          useRun.setState({ chooserOpen: true, chooserMode: "debug" });
        },
      },
      {
        id: "run.editConfigs",
        title: "Edit Configurations…",
        category: "Run",
        icon: "settings",
        when: "projectOpen",
        keywords: ["run configuration", "launch"],
        run: async ({ arg }) => {
          await ensureConfigs();
          useRun.setState({
            editorOpen: true,
            chooserOpen: false,
            editTarget: typeof arg === "string" ? arg : null,
          });
        },
      },
      {
        id: "run.importVscodeLaunch",
        title: "Import Run Configurations from .vscode/launch.json",
        category: "Run",
        when: "projectOpen",
        keywords: ["launch.json", "vscode", "visual studio code", "debug configuration"],
        run: () => openImport("vscode"),
      },
      {
        id: "run.importJetbrains",
        title: "Import Run Configurations from JetBrains (.run, .idea)",
        category: "Run",
        when: "projectOpen",
        keywords: ["pycharm", "webstorm", "intellij", "run.xml", "workspace.xml", "run configuration"],
        run: () => openImport("jetbrains"),
      },
      {
        id: "run.debugConfig",
        title: "Debug Configuration",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          await ensureConfigs();
          const config = configFromArg(arg);
          const show = arg && typeof arg === "object" && "show" in arg ? (arg as { show?: boolean }).show : undefined;
          if (config) await debugConfig(config, [], show);
        },
      },
      {
        id: "run.rerunFailed",
        title: "Rerun Failed Tests",
        category: "Run",
        icon: "rerun",
        when: "projectOpen && run.canRerunFailed",
        keywords: ["failed tests", "rerun"],
        run: async () => {
          const s = useRun.getState();
          const id =
            (s.activeSession && failedTests(s.activeSession).length ? s.activeSession : null) ??
            [...s.sessions].reverse().find((x) => failedTests(x.id).length > 0)?.id;
          if (!id || !(await rerunFailed(id)))
            notifications().notify({
              group: "run",
              level: "info",
              title: "No failed tests to rerun",
              key: "run-rerun-failed",
            });
        },
      },
      {
        id: "run.expandAllTests",
        title: "Expand All",
        category: "Run",
        icon: "expand-all",
        when: "projectOpen && activeToolWindow == 'run'",
        keyWhen: TEST_TREE_FOCUS,
        run: () => testTree.expandAll?.(),
      },
      {
        id: "run.collapseAllTests",
        title: "Collapse All",
        category: "Run",
        icon: "collapse-all",
        when: "projectOpen && activeToolWindow == 'run'",
        keyWhen: TEST_TREE_FOCUS,
        run: () => testTree.collapseAll?.(),
      },
      {
        id: "run.exportTestResults",
        title: "Export Test Results…",
        description: "Save the test results as an HTML report or IDEA's XML",
        category: "Run",
        icon: "export",
        when: "projectOpen && activeToolWindow == 'run'",
        keywords: ["test", "results", "report", "html", "xml", "save"],
        enabled: () => testTree.exportResults !== null,
        run: () => testTree.exportResults?.(),
      },
      {
        id: "run.toggleTestDurations",
        title: "Show Test Durations",
        category: "Run",
        when: "projectOpen",
        enabled: () => testTree.toggleDurations !== null,
        toggled: () => testTree.showDurations === true,
        run: () => testTree.toggleDurations?.(),
      },
      {
        id: "run.toggleTrackRunningTest",
        title: "Track Running Test",
        category: "Run",
        when: "projectOpen",
        enabled: () => testTree.toggleTrackRunning !== null,
        toggled: () => testTree.trackRunning === true,
        run: () => testTree.toggleTrackRunning?.(),
      },
      {
        id: "run.toggleSelectFirstFailedTest",
        title: "Select First Failed Test When Finished",
        category: "Run",
        when: "projectOpen",
        enabled: () => testTree.toggleSelectFirstFailed !== null,
        toggled: () => testTree.selectFirstFailed === true,
        run: () => testTree.toggleSelectFirstFailed?.(),
      },
      {
        id: "run.toggleNavigateWithSingleClick",
        title: "Navigate with Single Click",
        category: "Run",
        when: "projectOpen",
        enabled: () => testTree.toggleNavigateOnClick !== null,
        toggled: () => testTree.navigateOnClick === true,
        run: () => testTree.toggleNavigateOnClick?.(),
      },
      {
        id: "run.reloadConfigs",
        title: "Reload Run Configurations",
        category: "Run",
        icon: "refresh",
        when: "projectOpen",
        run: () => {
          clearRuntimeCache();
          return loadConfigs();
        },
      },
      {
        id: "run.agentStart",
        title: "Run Agent Command",
        description:
          "Runs `{ name, command, cwd, env }` from the MCP server's `run_command` in the agent tab `name`; throws when it did not start.",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: ({ arg }) => startAgentRun(arg as AgentRunRequest),
      },
      {
        id: "run.mcpStart",
        title: "Run Configuration for an Agent",
        description:
          "Starts the configuration the MCP server's `execute_run_configuration` prepared (before launch tasks done) in a Run tool window tab; throws when it did not start.",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          const session = await startRun(arg as import("@/bindings").RunConfig, undefined, undefined, {
            prepared: true,
          });
          if (!session || session.status === "failed") throw new Error("The run did not start");
        },
      },
      {
        id: "run.pluginStart",
        title: "Run Plugin Configuration",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          const a = arg as {
            config: import("@/bindings").RunConfig;
            debug: boolean;
            onExit: (code: number | null, stopped: boolean) => void;
          };
          if (a.debug && parsePluginJavaDebug(a.config)) {
            if (!getAction("debug.attach")) throw new Error("Debugger unavailable");
            const session = await debugPluginJava(a.config, { onExit: a.onExit });
            if (!session || session.status === "failed") throw new Error("Run did not start");
            if (session.runId === null && session.status === "finished") a.onExit(session.exitCode, !!session.stopped);
            return;
          }
          if (a.debug && attachesToChild(a.config)) {
            if (!getAction("debug.attach")) throw new Error("Debugger unavailable");
            const session = await debugAttachingToChild(a.config, { onExit: a.onExit });
            if (!session || session.status === "failed") throw new Error("Run did not start");
            if (session.runId === null && session.status === "finished") a.onExit(session.exitCode, !!session.stopped);
            return;
          }
          if (a.debug) {
            if (!getAction("debug.pluginStart")) throw new Error("Debugger unavailable");
            await executeActionOrThrow("debug.pluginStart", a);
            return;
          }
          const session = await startRun(a.config, undefined, undefined, { onExit: a.onExit });
          if (!session || session.status === "failed") throw new Error("Run did not start");
          if (session.runId === null && session.status === "finished") a.onExit(session.exitCode, !!session.stopped);
        },
      },
      {
        id: "run.pluginStop",
        title: "Stop Plugin Run",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          const { id } = (arg ?? {}) as { id?: string };
          if (!id) throw new Error("Missing run id");
          const runSession = useRun
            .getState()
            .sessions.find((s) => String(s.runId) === id || s.config.params?.["plugin.operation"] === id);
          if (runSession) {
            await stopSession(runSession.id);
            return;
          }
          const dbg = useDebugRunSessions
            .getState()
            .serviceSessions.find((d) => String(d.processId) === id && d.status !== "terminated");
          if (dbg) {
            await dbg.stop();
            return;
          }
          throw new Error(`No active run '${id}'`);
        },
      },
      {
        id: "run.pluginUpsert",
        title: "Save Plugin Run Configuration",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          const a = (arg ?? {}) as {
            pluginId?: string;
            draft?: {
              id: string | null;
              typeId: string;
              name: string;
              command: string | null;
              args: string[];
              cwd: string | null;
              env: [string, string][];
              params: [string, string][];
              allowParallel: boolean;
            };
            onSaved?: (id: string) => void;
          };
          if (!a.pluginId || !a.draft) throw new Error("Missing run configuration draft");
          await ensureConfigs();
          const kind = `plugin:${a.pluginId}:${a.draft.typeId}`;
          const existingAll = useRun.getState().configs;
          const userConfigs = existingAll.filter((c) => !c.detected);
          let id = a.draft.id?.trim() || "";
          if (id) {
            const match = existingAll.find((c) => c.id === id);
            if (match && match.kind !== kind) {
              throw new Error(`Configuration '${id}' belongs to '${match.kind}', not '${kind}'`);
            }
          } else {
            id = `${kind}:${crypto.randomUUID().slice(0, 8)}`;
          }
          const base = existingAll.find((c) => c.id === id);
          const nextConfig: RunConfig = {
            ...(base ?? {
              id,
              name: a.draft.name,
              kind,
              command: "",
              args: [],
              cwd: null,
              env: {},
              detected: false,
              isTest: false,
              debugAdapter: null,
              allowParallel: false,
              emulateTerminal: false,
              params: {},
            }),
            id,
            kind,
            name: a.draft.name,
            command: a.draft.command ?? base?.command ?? "",
            args: [...a.draft.args],
            cwd: a.draft.cwd,
            env: Object.fromEntries(a.draft.env),
            params: { ...(base?.params ?? {}), ...Object.fromEntries(a.draft.params) },
            allowParallel: a.draft.allowParallel,
            detected: false,
          };
          const updated = userConfigs.some((c) => c.id === id)
            ? userConfigs.map((c) => (c.id === id ? nextConfig : c))
            : [...userConfigs, nextConfig];
          const { saveUserConfigs } = await import("./store");
          await saveUserConfigs(updated, []);
          useRun.setState({ selectedId: id });
          a.onSaved?.(id);
        },
      },
      {
        id: "run.runConfig",
        title: "Run Configuration",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          await ensureConfigs();
          const config = configFromArg(arg);
          if (!config) return;
          // `{ config, onExit }`: told when the process exits, or right away when it didn't start.
          const onExit = (arg as { onExit?: (code: number | null, stopped: boolean) => void } | null)?.onExit;
          if (typeof onExit !== "function") {
            await startRun(config);
            return;
          }
          const session = await startRun(config, undefined, undefined, { onExit });
          if (!session || session.status === "failed") onExit(null, false);
          else if (session.runId === null && session.status === "finished") onExit(session.exitCode, !!session.stopped);
        },
      },
      {
        id: "run.withExecutor",
        title: "Run with Executor",
        description:
          "Runs with a contributed executor (`{ executor, config? }` or `{ executor, context }`): the given or selected configuration, or the context.",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          if (!arg || typeof arg !== "object" || typeof (arg as { executor?: unknown }).executor !== "string") return;
          const { executor, config, context } = arg as { executor: string; config?: unknown; context?: unknown };
          if (context !== undefined) {
            if (!(await executeContext(executor, context === true ? undefined : context))) nothingToRun();
            return;
          }
          await ensureConfigs();
          if (config === undefined && currentFileSelected()) {
            if (!(await executeContext(executor, CURRENT_FILE))) nothingToRun();
            return;
          }
          const target = config !== undefined ? configFromArg(config) : selectedConfig();
          if (!target) {
            useRun.setState({ chooserOpen: true, chooserMode: "run" });
            return;
          }
          await runWithExecutor(target, executor);
        },
      },
      {
        id: "run.createConfig",
        title: "Create Run Configuration",
        description:
          "Saves the given `RunConfig` as a user configuration and opens it in Edit Configurations; a saved one with its id opens unchanged.",
        category: "Run",
        hidden: true,
        when: "projectOpen",
        run: async ({ arg }) => {
          if (!arg || typeof arg !== "object") return;
          await ensureConfigs();
          const config = arg as RunConfig;
          const { configs, temporary } = useRun.getState();
          const created = createdConfigs(configs, temporary, config);
          if (created) await saveUserConfigs(created);
          selectConfig(config.id);
          useRun.setState({ editorOpen: true, chooserOpen: false, editTarget: config.id });
        },
      },
    ]),
    onIdeEvent("runExited", (e) => onRunExited(e.run, e.code)),
    onIdeEvent("projectRootsChanged", () => {
      scheduleReload();
    }),
    // Lets other title items follow the selected configuration (e.g. Build targets the selected run configuration).
    (() => {
      const syncBuildTarget = () => {
        const s = useRun.getState();
        const selected = s.configs.find((c) => c.id === s.selectedId);
        const projectRoot = useProject.getState().project?.root ?? null;
        const gradle = useBuildModel.getState().model?.gradle ?? [];
        const build = selectedBuildTarget(selected, projectRoot, gradle);
        setContext("run.selectedKind", selected?.kind ?? "");
        setContext("run.buildTarget", build.target);
        setContext("run.buildTargetName", build.name);
      };
      syncBuildTarget();
  const unsubRun = useRun.subscribe(() => {
        syncBuildTarget();
        setContext("run.updatableRunning", updatableSessions().length > 0);
      });
      const unsubModel = useBuildModel.subscribe(syncBuildTarget);
      const unsubProject = useProject.subscribe((s, prev) => {
        if (s.project?.root !== prev.project?.root) syncBuildTarget();
      });
      return () => {
        unsubRun();
        unsubModel();
        unsubProject();
        setContext("run.selectedKind", "");
        setContext("run.buildTarget", null);
        setContext("run.buildTargetName", null);
      };
    })(),
    // Agent tabs (`run_command`): the archive keeps at most Settings' number of them.
    useRun.subscribe((s, prev) => {
      if (s.sessions !== prev.sessions) trimAgentArchive();
    }),
    onWorkflowSettingsChange(() => agentRunSettings(), trimAgentArchive),
    (() => {
      let prevLocation = projectLocation(useProject.getState().project?.root);
      return useProject.subscribe((s, prev) => {
        const nextLocation = projectLocation(s.project?.root);
        if (nextLocation === prevLocation && s.project?.trusted === prev.project?.trusted) return;
        const wasRemote = !!prevLocation && parseRemoteLocation(prevLocation) !== null;
        prevLocation = nextLocation;
        resetRuns(!wasRemote);
        useStackTraces.setState({ tabs: [], dialog: null });
        if (s.project) void loadConfigs();
      });
    })(),
  ];

  setBeforeLaunchRunner(runBeforeLaunch);
  disposers.push(() => setBeforeLaunchRunner(null));
  provideRunConfigurationChecks(configurationChecks);
  disposers.push(() => provideRunConfigurationChecks(undefined));
  provideRunOutput({ subscribe: subscribeOutput });
  disposers.push(() => provideRunOutput(undefined));
  provideRunConfigurationLookup((kind, directory) => {
    const { project } = useProject.getState();
    if (!project?.trusted) return false;
    const owner = projectFolder(project, directory);
    if (!owner || !isSameOrInside(directory, owner.root)) return false;
    return useRun.getState().configs.some((config) => {
      if (config.kind !== kind) return false;
      const path = runDirectory(config.module ?? config.cwd);
      return isSameOrInside(path, owner.root) && projectFolder(project, path)?.root === owner.root;
    });
  });
  disposers.push(() => provideRunConfigurationLookup(undefined));
  if (hasProject()) void loadConfigs();

  disposers.push(watchSavesForAutoRerun());
  disposers.push(watchJetbrainsImportOffer());

  // Reload when run.toml or build files change on disk (cheap; detection is fast).
  disposers.push(
    onIdeEvent("fsChanged", (e) => {
      const paths = [...e.created, ...e.modified, ...e.removed];
      // A file that moved or was deleted leaves its context configuration behind.
      dropStaleContextConfigs(e.removed);
      if (paths.some((p) => CONFIG_FILES.test(p))) scheduleReload();
    }),
    onRunConfigurationsChanged(() => scheduleReload()),
    useContextKeys.subscribe((s, prev) => {
      if (prev["build.running"] && !s["build.running"]) scheduleReload();
    }),
    // Detected configs carry the selected toolchains (interpreter, JDK, Maven home and options).
    onIdeEvent("settingsChanged", (e) => {
      if (
        !e.key ||
        e.key === "languages" ||
        e.key.startsWith("languages.") ||
        e.key === "toolchains" ||
        e.key.startsWith("toolchains.")
      )
        scheduleReload();
    }),
  );

  // Hidden tabs pause rAF: move pending console flushes to timeouts (and back on
  // return) so output keeps draining while a run continues in the background.
  const onVisibility = () => rescheduleConsoleFlushes();
  document.addEventListener("visibilitychange", onVisibility);
  disposers.push(() => document.removeEventListener("visibilitychange", onVisibility));

  return () => {
    clearTimeout(reloadTimer);
    reloadTimer = undefined;
    reloadFirstAt = undefined;
    disposers.reverse().forEach((d) => d());
    resetRuns();
  };
}
