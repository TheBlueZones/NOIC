/** Native Chinese Requirement Workspace & Interactive CR Workbench feature registration. */
import { registerActions } from "@/platform/actions";
import { commands, isTauri } from "@/platform/ipc";
import { useProject } from "@/platform/project";
import { hasIcon } from "@/ui";
import { maybeEditorService, registerToolWindow, toolWindowService } from "@/workbench/contributions";
import { ReqWorkbenchView } from "./ReqWorkbenchView";
import { installWorkbenchSync, useReqWorkbench, useReqWorkbenchBadge } from "./store";

export const REQ_WORKBENCH_TOOL_WINDOW = "reqWorkbench";

/** Reports actual revealed source or diff viewport state back to the backend for Agent CLI telemetry. */
export function reportWorkbenchViewState(params: {
  activeFile?: string | null;
  activeLine?: number | null;
  viewKind: "diff" | "source";
  diffBase?: string | null;
  diffSide?: string | null;
  diffLine?: number | null;
  diffMode?: string | null;
  revealToken?: number | null;
}) {
  if (!isTauri()) return;
  const projectRoot = useProject.getState().project?.root ?? null;
  void commands
    .reqWorkbenchReportViewState({
      windowLabel: "",
      projectRoot,
      activeFile: params.activeFile ?? null,
      activeLine: params.activeLine ?? null,
      activeSignature: null,
      viewKind: params.viewKind,
      diffBase: params.diffBase ?? null,
      diffSide: params.diffSide ?? null,
      diffLine: params.diffLine ?? null,
      diffMode: params.diffMode ?? null,
      revealToken: params.revealToken ?? null,
      revealedAtMs: Date.now(),
    })
    .catch(() => {});
}

export function activate(): () => void {
  const unsubEditor = maybeEditorService()?.onActiveInputChange?.((input) => {
    if (!input || input.kind === "diff") return;
    if (typeof input.path === "string" && input.path.length > 0) {
      reportWorkbenchViewState({
        activeFile: input.path,
        activeLine: 1,
        viewKind: "source",
      });
    }
  });

  const disposers = [
    () => unsubEditor?.(),
    installWorkbenchSync(),
    registerToolWindow({
      id: REQ_WORKBENCH_TOOL_WINDOW,
      title: "需求工作台",
      icon: hasIcon("toolwindow-changes") ? "toolwindow-changes" : "list",
      anchor: "right",
      order: 5,
      stripe: "shown",
      requiresProject: false,
      component: ReqWorkbenchView,
      useBadge: useReqWorkbenchBadge,
    }),
    registerActions([
      {
        id: "reqWorkbench.show",
        title: "打开需求与 CR 工作台",
        category: "Tools",
        icon: hasIcon("toolwindow-changes") ? "toolwindow-changes" : "list",
        run: () => {
          toolWindowService().show(REQ_WORKBENCH_TOOL_WINDOW, true);
          void useReqWorkbench.getState().refresh();
        },
      },
      {
        id: "reqWorkbench.refresh",
        title: "刷新需求工作台与 CR 进度",
        category: "Tools",
        icon: "refresh",
        run: () => void useReqWorkbench.getState().refresh(),
      },
    ]),
  ];
  return () => disposers.reverse().forEach((d) => d());
}
