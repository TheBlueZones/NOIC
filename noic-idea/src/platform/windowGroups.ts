import { create } from "zustand";
import { call, commands, isTauri, onIdeEvent, type WindowTab } from "./ipc";
import { hasMachineRoute } from "./tauriCore";
import { startupLaunchHandled, startupLaunchedProject, useProject } from "./project";
import { setContext } from "./context";

export const useWindowGroup = create<{ tabs: WindowTab[]; groupName: string | null }>(() => ({
  tabs: [],
  groupName: null,
}));
useWindowGroup.subscribe((s) => setContext("windowGrouped", s.tabs.length > 1));

export function reorderedTabs(tabs: readonly WindowTab[], source: string, target: string): string[] {
  const labels = tabs.map((tab) => tab.label);
  const from = labels.indexOf(source);
  const to = labels.indexOf(target);
  if (from < 0 || to < 0 || from === to) return labels;
  labels.splice(to, 0, labels.splice(from, 1)[0]!);
  return labels;
}

export async function refreshWindowGroup() {
  if (!isTauri() || hasMachineRoute()) return;
  const tabs = await call(commands.windowGroupCurrent());
  const groupName = tabs.find((tab) => tab.groupName)?.groupName ?? null;
  useWindowGroup.setState({ tabs, groupName });
  setContext("windowGrouped", tabs.length > 1);
}

export async function selectWindowTab(label: string) {
  await call(commands.windowGroupSelect(label));
}

export async function cycleWindowTab(forward: boolean) {
  const tabs = useWindowGroup.getState().tabs;
  if (tabs.length < 2) return;
  const index = tabs.findIndex((tab) => tab.current);
  await selectWindowTab(tabs[(index + (forward ? 1 : -1) + tabs.length) % tabs.length]!.label);
}

let restoreInFlight: Promise<void> | null = null;
let restoreCompleted = false;

/**
 * Ensures startup window-group restoration for an open project has finished before signaling
 * startup readiness to the backend CLI barrier. Deduplicates concurrent calls from
 * `installWindowGroups` and `reopenLastProject`.
 */
export async function settleStartupWindowGroups(): Promise<void> {
  await startupLaunchHandled();
  if (!isTauri() || hasMachineRoute()) return;
  if (!useProject.getState().project || startupLaunchedProject()) return;
  if (restoreCompleted) return;
  if (!restoreInFlight) {
    const run = (async () => {
      await call(commands.windowGroupRestore());
      restoreCompleted = true;
      await refreshWindowGroup();
    })();
    restoreInFlight = run.finally(() => {
      if (restoreInFlight === run) restoreInFlight = null;
    });
  }
  await restoreInFlight;
}

/** Tests only. */
export function _resetWindowGroupsForTests() {
  restoreInFlight = null;
  restoreCompleted = false;
}

export function installWindowGroups(): () => void {
  if (!isTauri() || hasMachineRoute()) return () => {};
  let disposed = false;
  const refresh = () => void refreshWindowGroup().catch(console.warn);
  const restore = async () => {
    await startupLaunchHandled();
    if (disposed || !useProject.getState().project) return;
    // An explicit launch wins over the last session's windows, as in reopenLastProject:
    // starting with a folder restores nothing but that folder's own window.
    if (startupLaunchedProject()) return;
    await settleStartupWindowGroups();
  };
  const offEvent = onIdeEvent("windowGroupsChanged", refresh);
  const offProject = useProject.subscribe((state, prev) => {
    if (state.project?.root !== prev.project?.root) void restore().catch(console.warn);
  });
  refresh();
  void restore().catch(console.warn);
  return () => {
    disposed = true;
    restoreCompleted = false;
    offEvent();
    offProject();
  };
}
