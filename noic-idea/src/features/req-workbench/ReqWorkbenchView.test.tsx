import { describe, expect, it, vi, beforeEach } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { ReqWorkbenchView } from "./ReqWorkbenchView";
import { useReqWorkbench } from "./store";
import type { WorkbenchOverviewPayload } from "@/bindings";

vi.mock("@/platform/ipc", () => ({
  isTauri: () => true,
  call: vi.fn(),
  commands: {
    reqWorkbenchOverview: vi.fn(),
    reqWorkbenchCrAction: vi.fn(),
    reqWorkbenchOpenDiff: vi.fn(),
    reqWorkbenchSetChecklistSync: vi.fn(),
  },
}));

vi.mock("@/platform/clipboard", () => ({
  writeClipboardText: vi.fn(),
}));

const sampleOverview: WorkbenchOverviewPayload = {
  recordsRoot: "/tmp/demo-records",
  requirements: [
    {
      reqId: "REQ-9001",
      reqUrl: "https://example.invalid/req/REQ-9001",
      reqLabel: "REQ-9001 示例需求",
      shortName: "示例联调",
      stage: "ing",
      readOnly: false,
      dirPath: "/tmp/demo-records/ing/示例联调",
      status: "In Progress",
      lastActivity: "2026-12-23",
      completedAt: null,
      completionMode: null,
      worktreeCount: 2,
      openTodoCount: 1,
      doneTodoCount: 1,
    },
  ],
  active: {
    summary: {
      reqId: "REQ-9001",
      reqUrl: "https://example.invalid/req/REQ-9001",
      reqLabel: "REQ-9001 示例需求",
      shortName: "示例联调",
      stage: "ing",
      readOnly: false,
      dirPath: "/tmp/demo-records/ing/示例联调",
      status: "In Progress",
      lastActivity: "2026-12-23",
      completedAt: null,
      completionMode: null,
      worktreeCount: 2,
      openTodoCount: 1,
      doneTodoCount: 1,
    },
    groupName: "REQ-9001 示例联调",
    links: [
      {
        label: "恶意脚本链接",
        target: "javascript:alert(1)",
        sourceFile: "STATE.md",
        kind: "blockedUnsafe",
        resolvedPath: null,
        warning: "已拦截不安全链接协议或可疑语法",
      },
    ],
    todos: [{ text: "完成回归验证", done: false, sourceFile: "STATE.md", line: 12 }],
    verificationNotes: ["本地单测已通过"],
    worktrees: [],
    blockingErrors: [],
    checklistPath: "/tmp/demo-records/ing/示例联调/airecord/CR-CHECKLIST.md",
    checklistExists: true,
    checklistAutoSync: false,
  },
  diffs: [
    {
      baseInfo: {
        repoRoot: "/tmp/wt/order-svc",
        repoName: "order-svc",
        branch: "feat/req-9001",
        headOid: "abcdef12",
        source: "tmpMyDiffBase",
        status: "valid",
        statusMessage: "有效个人基准",
        effectiveBaseRef: "_tmp/my-diff-base/feat/req-9001",
        effectiveBaseOid: "11223344",
        confirmedHeadOid: "abcdef12",
        scopeDescription: "纯个人临时基准 ↔ 当前工作区",
        attributionWarnings: [],
        candidates: [],
      },
      files: [
        {
          repoRoot: "/tmp/wt/order-svc",
          relPath: "src/OrderService.java",
          absPath: "/tmp/wt/order-svc/src/OrderService.java",
          oldRelPath: null,
          oldAbsPath: null,
          status: "modified",
          inCommits: true,
          inStaged: true,
          inUnstaged: false,
          inUntracked: false,
          inUnsavedBuffer: false,
          addedLines: 8,
          removedLines: 2,
          firstTargetSide: "right",
          firstTargetLine: 18,
          hunks: [],
          functions: [
            {
              symbolId: "src/OrderService.java::demo.OrderService.submit(Long)",
              displayName: "OrderService.submit(Long)",
              fullSignature: "demo.OrderService.submit(Long)",
              kind: "method",
              side: "right",
              newStartLine: 15,
              newEndLine: 30,
              oldStartLine: 15,
              oldEndLine: 24,
              hunkCount: 2,
              addedLines: 8,
              removedLines: 2,
            },
          ],
          attribution: {
            source: "localUnknown",
            label: "本地变更 / 归属未知",
            agentId: null,
            taskId: null,
            recordedAt: null,
            currentHash: "h1",
            recordedHash: null,
          },
        },
      ],
      totalAdded: 8,
      totalRemoved: 2,
      committedCount: 1,
      stagedCount: 1,
      unstagedCount: 0,
      untrackedCount: 0,
      deletedCount: 0,
      renamedCount: 0,
      unsavedCount: 0,
    },
  ],
  cr: {
    reqKey: "/tmp/demo-records/ing/示例联调",
    sortMode: "entry_call_order",
    currentItemId: "order-svc::src/OrderService.java::demo.OrderService.submit(Long)",
    items: [
      {
        itemId: "order-svc::src/OrderService.java::demo.OrderService.submit(Long)",
        orderIndex: 1,
        repoName: "order-svc",
        repoRoot: "/tmp/wt/order-svc",
        relPath: "src/OrderService.java",
        absPath: "/tmp/wt/order-svc/src/OrderService.java",
        oldAbsPath: null,
        fileStatus: "modified",
        baseRef: "_tmp/my-diff-base/feat/req-9001",
        baseOid: "11223344",
        fullSignature: "demo.OrderService.submit(Long)",
        displayTitle: "OrderService.submit(Long)",
        symbolKind: "method",
        targetSide: "right",
        newStartLine: 15,
        newEndLine: 30,
        oldStartLine: 15,
        oldEndLine: 24,
        hunkCount: 2,
        addedLines: 8,
        removedLines: 2,
        lane: "red",
        riskReasons: ["命中事务注解 @Transactional"],
        checkpoints: ["核对事务传播与回滚异常"],
        evidenceRefs: [],
        status: "modifiedPendingReview",
        subNote: "失效待复核",
        excludeReason: null,
        invalidationReason: "原已通过结论已失效（函数代码变更），请重新复核",
        issues: [],
        agentNotes: [],
        callRank: 40,
        callsOut: [],
        calledBy: [],
        bodyFingerprint: "fp1",
        dependencyFingerprint: "dep1",
        humanSignedInChecklist: false,
        canApprove: true,
        approveBlockReason: null,
      },
    ],
    gates: [{ id: "workspace-clean", title: "2. 个人基线与工作区洁净度", passed: true, detail: "正常" }],
    gateAllPassed: true,
    repoEvidences: [],
    modificationQueue: [],
    checklist: {
      path: "/tmp/demo-records/ing/示例联调/airecord/CR-CHECKLIST.md",
      exists: true,
      autoSyncEnabled: false,
      readOnlyReason: "默认只读",
      hasAutoStateBlock: true,
      lastSyncError: null,
      humanSignedCount: 1,
      parsedBusinessRules: ["B1: 幂等提交"],
    },
    counts: {
      total: 1,
      pending: 0,
      modifying: 0,
      modifiedPendingReview: 1,
      approved: 0,
      excluded: 0,
      red: 1,
      yellow: 0,
      green: 0,
    },
  },
  evidence: {
    environmentsDir: "/tmp/demo-records/ing/示例联调/airecord/environments",
    runs: [],
    repoStatuses: [],
    missingNotice: "本地尚无运行证据",
    offlineOnlyNotice: "纯本地只读证据视图",
  },
  precheck: {
    reqId: "REQ-9001",
    shortName: "示例联调",
    stage: "ing",
    readyToArchive: false,
    readOnlyNotice: "严格只读归档预检",
    repos: [],
    incompleteCrCount: 1,
    pendingQueueCount: 0,
    openTodoCount: 1,
    blockers: ["尚有 1 项 CR 未完成"],
    warnings: [],
  },
};

describe("ReqWorkbenchView", () => {
  beforeEach(() => {
    useReqWorkbench.setState({
      tab: "overview",
      overview: sampleOverview,
      loading: false,
      error: null,
      notice: null,
    });
  });

  it("renders requirement overview, blocked unsafe links, personal diff, CR invalidation, and read-only precheck", () => {
    render(<ReqWorkbenchView />);
    expect(screen.getAllByText(/REQ-9001/).length).toBeGreaterThan(0);
    expect(screen.getByText(/已拦截不安全链接协议或可疑语法/)).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /个人 Diff/ }));
    expect(screen.getByText(/OrderService\.submit\(Long\)/)).toBeTruthy();
    expect(screen.getByText(/本地变更 \/ 归属未知/)).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /逐函数 CR/ }));
    expect(screen.getByText(/原已通过结论已失效（函数代码变更）/)).toBeTruthy();
    expect(screen.getByText(/命中事务注解 @Transactional/)).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: /证据\/收尾/ }));
    expect(screen.getByText(/严格只读归档预检/)).toBeTruthy();
    expect(screen.getByText(/尚有 1 项 CR 未完成/)).toBeTruthy();
  });

  it("disables write actions for archived done/ requirements", () => {
    const doneOverview: WorkbenchOverviewPayload = {
      ...sampleOverview,
      active: {
        ...sampleOverview.active!,
        summary: { ...sampleOverview.active!.summary, stage: "done", readOnly: true },
      },
    };
    useReqWorkbench.setState({ tab: "cr", overview: doneOverview });
    render(<ReqWorkbenchView />);
    expect(screen.getByText(/已归档需求（done\/）· 只读保护/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "确认通过" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "要求修改（入队并继续）" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("disables approve button and shows reason when per-repo snapshot evidence is missing or stale", () => {
    const blockedOverview: WorkbenchOverviewPayload = {
      ...sampleOverview,
      cr: {
        ...sampleOverview.cr!,
        gateAllPassed: false,
        items: [
          {
            ...sampleOverview.cr!.items[0]!,
            canApprove: false,
            approveBlockReason: "仓库 order-svc 同 HEAD 后存在未验证的本地逻辑改动，待补当前快照验证",
          },
        ],
      },
    };
    useReqWorkbench.setState({ tab: "cr", overview: blockedOverview });
    render(<ReqWorkbenchView />);
    expect(screen.getByText(/不可新签通过：仓库 order-svc 同 HEAD 后存在未验证的本地逻辑改动/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "确认通过" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "要求修改（入队并继续）" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("submits direct DOM textarea edits (e.g. Accessibility / IME) without requiring React onChange", async () => {
    const crActionSpy = vi.fn().mockResolvedValue(sampleOverview.cr);
    useReqWorkbench.setState({ tab: "cr", overview: sampleOverview, crAction: crActionSpy });
    render(<ReqWorkbenchView />);
    const ta = screen.getByPlaceholderText(/填写修改指令/) as HTMLTextAreaElement;
    ta.value = "请补充参数校验日志";
    fireEvent.click(screen.getByRole("button", { name: "要求修改（入队并继续）" }));
    expect(crActionSpy).toHaveBeenCalledWith(
      "order-svc::src/OrderService.java::demo.OrderService.submit(Long)",
      "request_modify",
      "请补充参数校验日志",
    );
    await vi.waitFor(() => {
      expect(ta.value).toBe("");
    });
  });
});
