/** State store and IPC bridge for the native Chinese Requirement & Interactive CR Workbench. */
import { create } from "zustand";
import { call, commands, isTauri } from "@/platform/ipc";
import type {
  CallChainNode,
  CrChecklistInfo,
  CrSessionState,
  DiffChangeStatus,
  InterfaceDraft,
  JavaEntryPoint,
  PersonalBaseInfo,
  RequirementDetail,
  WorkbenchOverviewPayload,
} from "@/bindings";

export type WorkbenchTab = "overview" | "diff" | "cr" | "java" | "evidence";

interface ReqWorkbenchUiState {
  tab: WorkbenchTab;
  overview: WorkbenchOverviewPayload | null;
  javaEntries: JavaEntryPoint[];
  selectedEntrySig: string | null;
  callChain: CallChainNode | null;
  draft: InterfaceDraft | null;
  loading: boolean;
  javaLoading: boolean;
  error: string | null;
  notice: string | null;
  setTab(tab: WorkbenchTab): void;
  clearMessages(): void;
  refresh(): Promise<void>;
  setRecordsRoot(root: string): Promise<void>;
  openRequirement(query: string, root?: string | null): Promise<RequirementDetail | null>;
  setBase(repoRoot: string, baseRef: string): Promise<PersonalBaseInfo | null>;
  clearBase(repoRoot: string): Promise<PersonalBaseInfo | null>;
  openPersonalDiff(params: {
    repoRoot: string;
    filePath: string;
    oldFilePath?: string | null;
    baseRef: string;
    fileStatus: DiffChangeStatus;
    side: string;
    line: number;
  }): Promise<void>;
  openLocalFile(filePath: string, line?: number, projectRoot?: string | null): Promise<void>;
  crAction(itemId: string, action: string, note?: string | null): Promise<CrSessionState | null>;
  approveGreen(): Promise<CrSessionState | null>;
  setCrView(sortMode?: string | null, currentItemId?: string | null): Promise<void>;
  setChecklistSync(enabled: boolean): Promise<CrChecklistInfo | null>;
  syncChecklistNow(): Promise<CrChecklistInfo | null>;
  loadJavaEntries(): Promise<void>;
  traceCallChain(signature: string, maxDepth?: number): Promise<void>;
  generateDraft(signature: string): Promise<void>;
}

function errMsg(e: unknown): string {
  if (e && typeof e === "object" && "message" in e && typeof (e as { message: unknown }).message === "string") {
    return (e as { message: string }).message;
  }
  return e instanceof Error ? e.message : String(e);
}

export const useReqWorkbench = create<ReqWorkbenchUiState>((set, get) => ({
  tab: "overview",
  overview: null,
  javaEntries: [],
  selectedEntrySig: null,
  callChain: null,
  draft: null,
  loading: false,
  javaLoading: false,
  error: null,
  notice: null,

  setTab: (tab) => {
    set({ tab });
    if (tab === "java" && get().javaEntries.length === 0) {
      void get().loadJavaEntries();
    }
  },
  clearMessages: () => set({ error: null, notice: null }),

  refresh: async () => {
    if (!isTauri()) return;
    set({ loading: true, error: null });
    try {
      const overview = await call(commands.reqWorkbenchOverview());
      set({ overview, loading: false });
    } catch (e) {
      set({ loading: false, error: errMsg(e) });
    }
  },

  setRecordsRoot: async (root) => {
    if (!isTauri()) return;
    set({ loading: true, error: null, notice: null });
    try {
      const list = await call(commands.reqWorkbenchSetRoot(root));
      const overview = await call(commands.reqWorkbenchOverview());
      set({
        overview,
        loading: false,
        notice: `已设置本地记录根目录，发现 ${list.length} 条需求记录`,
      });
    } catch (e) {
      set({ loading: false, error: errMsg(e) });
    }
  },

  openRequirement: async (query, root = null) => {
    if (!isTauri()) return null;
    set({ loading: true, error: null, notice: null });
    try {
      const detail = await call(commands.reqWorkbenchOpen(query, root));
      const overview = await call(commands.reqWorkbenchOverview());
      set({
        overview,
        loading: false,
        javaEntries: [],
        callChain: null,
        draft: null,
        notice: detail.summary.readOnly
          ? `已以只读模式打开归档需求「${detail.summary.shortName}」（${detail.worktrees.length} 仓）`
          : `已在分组窗口「${detail.groupName}」打开 ${detail.worktrees.length} 个工作树`,
      });
      return detail;
    } catch (e) {
      set({ loading: false, error: errMsg(e) });
      return null;
    }
  },

  setBase: async (repoRoot, baseRef) => {
    if (!isTauri()) return null;
    set({ loading: true, error: null, notice: null });
    try {
      const info = await call(commands.reqWorkbenchSetBase(repoRoot, baseRef));
      const overview = await call(commands.reqWorkbenchOverview());
      set({
        overview,
        loading: false,
        notice: `已为 ${info.repoName} 记住个人基准：${info.effectiveBaseRef ?? baseRef}`,
      });
      return info;
    } catch (e) {
      set({ loading: false, error: errMsg(e) });
      return null;
    }
  },

  clearBase: async (repoRoot) => {
    if (!isTauri()) return null;
    set({ loading: true, error: null, notice: null });
    try {
      const info = await call(commands.reqWorkbenchClearBase(repoRoot));
      const overview = await call(commands.reqWorkbenchOverview());
      set({ overview, loading: false, notice: `已清除 ${info.repoName} 的自定义记住基准` });
      return info;
    } catch (e) {
      set({ loading: false, error: errMsg(e) });
      return null;
    }
  },

  openPersonalDiff: async ({ repoRoot, filePath, oldFilePath = null, baseRef, fileStatus, side, line }) => {
    if (!isTauri()) return;
    set({ error: null });
    try {
      await call(
        commands.reqWorkbenchOpenDiff(repoRoot, filePath, oldFilePath, baseRef, fileStatus, side, Math.max(1, line)),
      );
    } catch (e) {
      set({ error: errMsg(e) });
    }
  },

  openLocalFile: async (filePath, line = 1, projectRoot = null) => {
    if (!isTauri()) return;
    set({ error: null });
    try {
      await call(commands.reqWorkbenchOpenFile(projectRoot, filePath, Math.max(1, line)));
    } catch (e) {
      set({ error: errMsg(e) });
    }
  },

  crAction: async (itemId, action, note = null) => {
    if (!isTauri()) return null;
    set({ error: null, notice: null });
    try {
      const cr = await call(commands.reqWorkbenchCrAction(itemId, action, note));
      set((s) => ({
        overview: s.overview ? { ...s.overview, cr } : s.overview,
        notice:
          action === "approve"
            ? "已标记通过并推进到下一待审项"
            : action === "request_modify"
              ? "已加入本地异步修改队列，并自动推进下一项"
              : action === "exclude"
                ? "已记录原因并标记排除"
                : "已更新 CR 条目",
      }));
      return cr;
    } catch (e) {
      set({ error: errMsg(e) });
      return null;
    }
  },

  approveGreen: async () => {
    if (!isTauri()) return null;
    set({ error: null, notice: null });
    try {
      const cr = await call(commands.reqWorkbenchCrApproveGreen());
      set((s) => ({
        overview: s.overview ? { ...s.overview, cr } : s.overview,
        notice: "已完成绿道批量通过",
      }));
      return cr;
    } catch (e) {
      set({ error: errMsg(e) });
      return null;
    }
  },

  setCrView: async (sortMode = null, currentItemId = null) => {
    if (!isTauri()) return;
    // Optimistically update current selection immediately for instant UI feedback.
    if (currentItemId) {
      set((s) => ({
        overview:
          s.overview && s.overview.cr
            ? { ...s.overview, cr: { ...s.overview.cr, currentItemId } }
            : s.overview,
      }));
    }
    try {
      const cr = await call(commands.reqWorkbenchCrSetView(sortMode, currentItemId));
      set((s) => ({ overview: s.overview ? { ...s.overview, cr } : s.overview }));
    } catch (e) {
      set({ error: errMsg(e) });
    }
  },

  setChecklistSync: async (enabled) => {
    if (!isTauri()) return null;
    set({ error: null, notice: null });
    try {
      const info = await call(commands.reqWorkbenchSetChecklistSync(enabled));
      const overview = await call(commands.reqWorkbenchOverview());
      set({
        overview,
        notice: enabled ? "已显式开启 CR-CHECKLIST.md 的 AUTO-STATE 区同步" : "已关闭 AUTO-STATE 自动同步（只读）",
      });
      return info;
    } catch (e) {
      set({ error: errMsg(e) });
      return null;
    }
  },

  syncChecklistNow: async () => {
    if (!isTauri()) return null;
    set({ error: null, notice: null });
    try {
      const info = await call(commands.reqWorkbenchSyncChecklist());
      const overview = await call(commands.reqWorkbenchOverview());
      set({ overview, notice: "已安全同步 CR-CHECKLIST.md 顶部 AUTO-STATE 区块" });
      return info;
    } catch (e) {
      set({ error: errMsg(e) });
      return null;
    }
  },

  loadJavaEntries: async () => {
    if (!isTauri()) return;
    set({ javaLoading: true, error: null });
    try {
      const entries = await call(commands.reqWorkbenchJavaEntries());
      set({ javaEntries: entries, javaLoading: false });
    } catch (e) {
      set({ javaLoading: false, error: errMsg(e) });
    }
  },

  traceCallChain: async (signature, maxDepth = 6) => {
    if (!isTauri()) return;
    set({ javaLoading: true, selectedEntrySig: signature, error: null });
    try {
      const callChain = await call(commands.reqWorkbenchTraceCallChain(signature, maxDepth));
      set({ callChain, javaLoading: false });
    } catch (e) {
      set({ javaLoading: false, error: errMsg(e) });
    }
  },

  generateDraft: async (signature) => {
    if (!isTauri()) return;
    set({ javaLoading: true, selectedEntrySig: signature, error: null });
    try {
      const draft = await call(commands.reqWorkbenchGenerateDraft(signature));
      set({ draft, javaLoading: false });
    } catch (e) {
      set({ javaLoading: false, error: errMsg(e) });
    }
  },
}));

export function useReqWorkbenchBadge(): number | null {
  return useReqWorkbench((s) => {
    const counts = s.overview?.cr?.counts;
    if (!counts) return null;
    const pending = counts.pending + counts.modifying + counts.modifiedPendingReview;
    return pending > 0 ? pending : null;
  });
}

export function installWorkbenchSync(): () => void {
  if (!isTauri()) return () => {};
  let disposed = false;
  let unlisten: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const scheduleRefresh = () => {
    if (disposed || document.visibilityState === "hidden") return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (!disposed) void useReqWorkbench.getState().refresh();
    }, 180);
  };
  void import("@tauri-apps/api/event").then(async ({ listen }) => {
    const off = await listen("openidea://req-workbench-changed", scheduleRefresh);
    if (disposed) off();
    else unlisten = off;
  });
  return () => {
    disposed = true;
    clearTimeout(timer);
    unlisten?.();
  };
}
