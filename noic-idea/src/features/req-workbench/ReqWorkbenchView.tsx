/** Native Chinese Requirement Workspace & Interactive CR Workbench tool window. */
import { useEffect, useMemo, useRef, useState } from "react";
import clsx from "clsx";
import { writeClipboardText } from "@/platform/clipboard";
import type {
  BaseHealthStatus,
  CallChainNode,
  CrItem,
  CrStatus,
  RepoPersonalDiff,
  RiskLane,
} from "@/bindings";
import { useReqWorkbench, type WorkbenchTab } from "./store";
import styles from "./ReqWorkbenchView.module.css";

const TABS: Array<{ id: WorkbenchTab; label: string }> = [
  { id: "overview", label: "需求概览" },
  { id: "diff", label: "个人 Diff" },
  { id: "cr", label: "逐函数 CR" },
  { id: "java", label: "调用链/草稿" },
  { id: "evidence", label: "证据/收尾" },
];

function laneClass(lane: RiskLane): string {
  return lane === "red" ? styles.laneRed! : lane === "yellow" ? styles.laneYellow! : styles.laneGreen!;
}

function laneLabel(lane: RiskLane): string {
  return lane === "red" ? "红道" : lane === "yellow" ? "黄道" : "绿道";
}

function crStatusLabel(status: CrStatus): string {
  switch (status) {
    case "pending":
      return "待审";
    case "modifying":
      return "修改中";
    case "modifiedPendingReview":
      return "已改待复核";
    case "approved":
      return "已通过";
    case "excluded":
      return "已排除";
  }
}

function crStatusClass(status: CrStatus): string {
  switch (status) {
    case "approved":
      return styles.stateOk!;
    case "excluded":
      return styles.muted!;
    case "modifying":
    case "modifiedPendingReview":
      return styles.stateWarn!;
    default:
      return "";
  }
}

function baseStatusBadge(status: BaseHealthStatus): { label: string; cls: string } {
  switch (status) {
    case "valid":
      return { label: "基准有效", cls: styles.stateOk! };
    case "unconfigured":
      return { label: "未配置基准", cls: styles.stateErr! };
    case "missingRef":
      return { label: "基准缺失", cls: styles.stateErr! };
    case "stale":
      return { label: "基准已过期", cls: styles.stateWarn! };
    case "conflict":
      return { label: "存在冲突", cls: styles.stateErr! };
    case "ambiguousMergeAttribution":
      return { label: "归属不明", cls: styles.stateWarn! };
  }
}

export function ReqWorkbenchView() {
  const {
    tab,
    setTab,
    overview,
    javaEntries,
    selectedEntrySig,
    callChain,
    draft,
    loading,
    javaLoading,
    error,
    notice,
    clearMessages,
    refresh,
    setRecordsRoot,
    openRequirement,
    setBase,
    clearBase,
    openPersonalDiff,
    openLocalFile,
    crAction,
    approveGreen,
    setCrView,
    setChecklistSync,
    syncChecklistNow,
    loadJavaEntries,
    traceCallChain,
    generateDraft,
  } = useReqWorkbench();

  const [rootInput, setRootInput] = useState("");
  const [reqQuery, setReqQuery] = useState("");
  const [customBaseByRepo, setCustomBaseByRepo] = useState<Record<string, string>>({});
  const actionRef = useRef<HTMLTextAreaElement>(null);
  const callChainRef = useRef<HTMLDivElement>(null);
  const draftRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (callChain) {
      callChainRef.current?.scrollIntoView?.({ block: "start" });
    }
  }, [callChain]);

  useEffect(() => {
    if (draft) {
      draftRef.current?.scrollIntoView?.({ block: "start" });
    }
  }, [draft]);

  const runCrAction = async (itemId: string, action: string, withNote: boolean) => {
    const note = withNote ? (actionRef.current?.value ?? "") : null;
    const res = await crAction(itemId, action, note);
    if (res && actionRef.current) {
      actionRef.current.value = "";
    }
  };

  useEffect(() => {
    if (!overview) void refresh();
  }, [overview, refresh]);

  useEffect(() => {
    if (overview?.recordsRoot && !rootInput) {
      setRootInput(overview.recordsRoot);
    }
  }, [overview?.recordsRoot, rootInput]);

  const active = overview?.active ?? null;
  const cr = overview?.cr ?? null;
  const isReadOnly = active?.summary.readOnly ?? false;

  const currentCrItem: CrItem | null = useMemo(() => {
    if (!cr || cr.items.length === 0) return null;
    return cr.items.find((i) => i.itemId === cr.currentItemId) ?? cr.items[0] ?? null;
  }, [cr]);

  const pickRootFolder = async () => {
    try {
      const { open } = await import("@/platform/dialog");
      const picked = await open({ directory: true, multiple: false, title: "选择本地需求记录根目录" });
      if (typeof picked === "string" && picked.trim()) {
        setRootInput(picked);
        await setRecordsRoot(picked);
      }
    } catch {
      /* dialog unavailable in unit tests */
    }
  };

  const jumpCrItemDiff = (item: CrItem) => {
    const line = item.targetSide === "left" ? (item.oldStartLine ?? 1) : (item.newStartLine ?? item.oldStartLine ?? 1);
    void openPersonalDiff({
      repoRoot: item.repoRoot,
      filePath: item.absPath,
      oldFilePath: item.oldAbsPath,
      baseRef: item.baseRef,
      fileStatus: item.fileStatus,
      side: item.targetSide,
      line,
    });
  };

  const stepCr = (dir: -1 | 1) => {
    if (!cr || cr.items.length === 0) return;
    const idx = cr.items.findIndex((i) => i.itemId === currentCrItem?.itemId);
    const nextIdx = idx < 0 ? 0 : (idx + dir + cr.items.length) % cr.items.length;
    const target = cr.items[nextIdx]!;
    void setCrView(null, target.itemId);
    jumpCrItemDiff(target);
  };

  return (
    <div className={styles.root} data-testid="req-workbench-root">
      {/* 顶部记录根目录与需求切换栏 */}
      <div className={styles.topBar}>
        <div className={styles.row}>
          <input
            className={clsx(styles.input, styles.grow)}
            value={rootInput}
            onChange={(e) => setRootInput(e.target.value)}
            placeholder="本地记录根目录（含 todo / ing / done）"
            aria-label="本地记录根目录"
          />
          <button type="button" className={styles.btn} onClick={() => void pickRootFolder()}>
            选择目录
          </button>
          <button
            type="button"
            className={styles.btn}
            disabled={!rootInput.trim() || loading}
            onClick={() => void setRecordsRoot(rootInput.trim())}
          >
            加载
          </button>
          <button type="button" className={styles.btn} disabled={loading} onClick={() => void refresh()}>
            刷新
          </button>
        </div>

        <div className={styles.row}>
          <select
            className={clsx(styles.select, styles.grow)}
            value={reqQuery}
            onChange={(e) => setReqQuery(e.target.value)}
            aria-label="选择需求"
          >
            <option value="">
              {overview?.requirements.length
                ? `选择需求（共 ${overview.requirements.length} 条）…`
                : "请先加载本地记录根目录"}
            </option>
            {(overview?.requirements ?? []).map((r) => (
              <option key={r.dirPath} value={r.dirPath}>
                [{r.stage}] {r.reqId ? `${r.reqId} · ` : ""}
                {r.shortName}
                {r.readOnly ? "（只读归档）" : ""}
              </option>
            ))}
          </select>
          <input
            className={styles.input}
            style={{ width: 110 }}
            value={reqQuery}
            onChange={(e) => setReqQuery(e.target.value)}
            placeholder="编号 / 短名"
            aria-label="输入需求编号或短名"
          />
          <button
            type="button"
            className={clsx(styles.btn, styles.btnPrimary)}
            disabled={!reqQuery.trim() || loading}
            onClick={() => void openRequirement(reqQuery.trim(), rootInput.trim() || null)}
          >
            打开工作区
          </button>
        </div>

        {isReadOnly && (
          <div className={styles.bannerReadOnly}>
            已归档需求（done/）· 只读保护：可查看差异、CR 历史与运行证据，禁止写入签字或修改清单
          </div>
        )}
      </div>

      {/* 导航 Tabs */}
      <div className={styles.tabs} role="tablist" aria-label="需求工作台模块">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            className={clsx(styles.tab, tab === t.id && styles.tabActive)}
            onClick={() => setTab(t.id)}
          >
            {t.label}
            {t.id === "cr" && cr ? ` (${cr.counts.approved}/${cr.counts.total})` : ""}
          </button>
        ))}
      </div>

      {/* 内容主体 */}
      <div className={styles.body}>
        {error && (
          <div className={styles.bannerError} role="alert">
            <div>{error}</div>
            <button type="button" className={styles.btn} style={{ marginTop: 4 }} onClick={clearMessages}>
              关闭提示
            </button>
          </div>
        )}
        {notice && (
          <div className={styles.bannerNotice} role="status">
            {notice}
          </div>
        )}

        {/* TAB 1: 多仓需求工作区概览 */}
        {tab === "overview" && (
          <>
            {!active ? (
              <div className={styles.card}>
                <div className={styles.cardTitle}>尚未打开多仓需求工作区</div>
                <div className={styles.muted}>
                  请选择包含 <code>todo / ing / done</code> 的本地记录根目录，按主需求编号、短名或子目录打开需求。
                  工具会在打开前严格核对 <code>airecord/WORKTREES.md</code> 的规范化 Worktree 路径与实际 Git
                  分支，拦截缺失路径、误指主仓、分支漂移与同号冲突，再复用命名窗口组打开全部目标仓库。
                </div>
              </div>
            ) : (
              <>
                <div className={styles.card}>
                  <div className={styles.cardTitle}>
                    <span>
                      {active.summary.reqId ? `[${active.summary.reqId}] ` : ""}
                      {active.summary.shortName}
                    </span>
                    <span className={clsx(styles.badge, isReadOnly ? styles.stateWarn : styles.stateOk)}>
                      {active.summary.stage} {isReadOnly ? "· 只读" : ""}
                    </span>
                  </div>
                  <div className={styles.muted}>
                    窗口分组：<strong>{active.groupName}</strong> · 状态：{active.summary.status ?? "—"} · 最近活跃：
                    {active.summary.lastActivity ?? "—"}
                  </div>
                  <div className={styles.mono}>{active.summary.dirPath}</div>
                  {active.blockingErrors.length > 0 && (
                    <div className={styles.bannerError}>
                      前置校验阻塞项：
                      {active.blockingErrors.map((b, i) => (
                        <div key={i}>• {b}</div>
                      ))}
                    </div>
                  )}
                </div>

                {/* 多仓 Worktree 列表 */}
                <div className={styles.card}>
                  <div className={styles.cardTitle}>
                    <span>关联 Worktree 仓库 ({active.worktrees.length})</span>
                  </div>
                  <div className={styles.list}>
                    {active.worktrees.map((wt) => {
                      const ok = wt.validation === "ok";
                      return (
                        <div key={`${wt.repoName}:${wt.worktreePath}`} className={styles.card}>
                          <div className={styles.row}>
                            <strong>{wt.repoName}</strong>
                            <span className={clsx(styles.badge, ok ? styles.stateOk : styles.stateErr)}>
                              {ok ? "校验通过" : wt.validation}
                            </span>
                            {wt.dirtyCount > 0 && (
                              <span className={clsx(styles.badge, styles.stateWarn)}>脏文件 {wt.dirtyCount}</span>
                            )}
                            {wt.ahead != null && wt.ahead > 0 && (
                              <span className={styles.badge}>领先 {wt.ahead}</span>
                            )}
                          </div>
                          <div className={styles.muted}>
                            期望分支：<code>{wt.expectedBranch || "—"}</code> ｜ 实际分支：
                            <code>{wt.actualBranch ?? "detached"}</code>
                            {wt.purpose ? ` ｜ 用途：${wt.purpose}` : ""}
                          </div>
                          <div className={styles.mono}>{wt.worktreePath}</div>
                          {wt.validationMessage && <div className={styles.bannerError}>{wt.validationMessage}</div>}
                        </div>
                      );
                    })}
                  </div>
                </div>

                {/* 文档 / 方案 / 任务链接 */}
                <div className={styles.card}>
                  <div className={styles.cardTitle}>
                    <span>文档、方案与任务链接 ({active.links.length})</span>
                    <span className={styles.muted}>纯本地读取 · 不自动访网</span>
                  </div>
                  <div className={styles.list}>
                    {active.links.map((link, idx) => (
                      <div key={`${link.target}-${idx}`} className={styles.row}>
                        <span className={styles.badge}>
                          {link.kind === "localFile" ? "本地" : link.kind === "externalUrl" ? "外链" : "已拦截"}
                        </span>
                        <span className={styles.grow} title={link.target}>
                          {link.label} <span className={styles.muted}>({link.sourceFile})</span>
                        </span>
                        {link.kind === "localFile" && link.resolvedPath && !link.warning && (
                          <button
                            type="button"
                            className={styles.btn}
                            onClick={() => void openLocalFile(link.resolvedPath!, 1)}
                          >
                            打开
                          </button>
                        )}
                        {link.kind === "externalUrl" && (
                          <button
                            type="button"
                            className={styles.btn}
                            onClick={() => void writeClipboardText(link.target)}
                          >
                            复制链接
                          </button>
                        )}
                        {link.warning && <span className={styles.stateErr}>{link.warning}</span>}
                      </div>
                    ))}
                  </div>
                </div>

                {/* 未办事项与验证进度 */}
                <div className={styles.card}>
                  <div className={styles.cardTitle}>
                    <span>
                      STATE.md 事项与验证进度（已完成 {active.summary.doneTodoCount} /{" "}
                      {active.summary.doneTodoCount + active.summary.openTodoCount}）
                    </span>
                  </div>
                  <div className={styles.list}>
                    {active.todos.map((todo, idx) => (
                      <button
                        key={idx}
                        type="button"
                        className={styles.clickRow}
                        onClick={() => void openLocalFile(`${active.summary.dirPath}/STATE.md`, todo.line)}
                      >
                        <span>
                          {todo.done ? "☑" : "☐"} {todo.text}
                        </span>
                        <span className={styles.muted}>L{todo.line}</span>
                      </button>
                    ))}
                    {active.verificationNotes.map((note, idx) => (
                      <div key={`v-${idx}`} className={styles.muted}>
                        • {note}
                      </div>
                    ))}
                  </div>
                </div>
              </>
            )}
          </>
        )}

        {/* TAB 2: 按仓个人 Diff */}
        {tab === "diff" && (
          <>
            {(overview?.diffs ?? []).length === 0 ? (
              <div className={styles.card}>
                <div className={styles.muted}>当前没有已打开的 Git 仓库。请先打开需求工作区或项目。</div>
              </div>
            ) : (
              (overview?.diffs ?? []).map((repoDiff) => (
                <RepoPersonalDiffCard
                  key={repoDiff.baseInfo.repoRoot}
                  repoDiff={repoDiff}
                  customBase={customBaseByRepo[repoDiff.baseInfo.repoRoot] ?? ""}
                  onCustomBaseChange={(v) =>
                    setCustomBaseByRepo((prev) => ({ ...prev, [repoDiff.baseInfo.repoRoot]: v }))
                  }
                  onSelectBase={(refName) => void setBase(repoDiff.baseInfo.repoRoot, refName)}
                  onClearBase={() => void clearBase(repoDiff.baseInfo.repoRoot)}
                  onOpenDiff={(filePath, oldPath, status, side, line) => {
                    const baseRef = repoDiff.baseInfo.effectiveBaseRef;
                    if (!baseRef) return;
                    void openPersonalDiff({
                      repoRoot: repoDiff.baseInfo.repoRoot,
                      filePath,
                      oldFilePath: oldPath,
                      baseRef,
                      fileStatus: status,
                      side,
                      line,
                    });
                  }}
                />
              ))
            )}
          </>
        )}

        {/* TAB 3: 逐函数 CR */}
        {tab === "cr" && cr && (
          <>
            {/* 紧凑五态 + 三车道统计与快捷栏 */}
            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>
                  CR 进度：已通过 {cr.counts.approved} / {cr.counts.total}（排除 {cr.counts.excluded}）
                </span>
                <div className={styles.row}>
                  <select
                    className={styles.select}
                    value={cr.sortMode}
                    onChange={(e) => void setCrView(e.target.value, null)}
                    aria-label="CR 排序方式"
                  >
                    <option value="entry_call_order">按入口与调用链排序</option>
                    <option value="repo_file">按仓库与文件排序</option>
                  </select>
                </div>
              </div>
              <div className={styles.wrapRow}>
                <span className={styles.badge}>待审 {cr.counts.pending}</span>
                <span className={clsx(styles.badge, styles.stateWarn)}>修改中 {cr.counts.modifying}</span>
                <span className={clsx(styles.badge, styles.stateWarn)}>
                  已改待复核 {cr.counts.modifiedPendingReview}
                </span>
                <span className={clsx(styles.badge, styles.laneRed)}>红道 {cr.counts.red}</span>
                <span className={clsx(styles.badge, styles.laneYellow)}>黄道 {cr.counts.yellow}</span>
                <span className={clsx(styles.badge, styles.laneGreen)}>绿道 {cr.counts.green}</span>
              </div>
              <div className={styles.wrapRow}>
                <button type="button" className={styles.btn} onClick={() => stepCr(-1)} disabled={!cr.items.length}>
                  上一项
                </button>
                <button type="button" className={styles.btn} onClick={() => stepCr(1)} disabled={!cr.items.length}>
                  下一项
                </button>
                <button
                  type="button"
                  className={styles.btn}
                  disabled={!currentCrItem}
                  onClick={() => currentCrItem && jumpCrItemDiff(currentCrItem)}
                >
                  跳双栏 Diff
                </button>
                <button
                  type="button"
                  className={styles.btn}
                  disabled={isReadOnly || !cr.gateAllPassed || cr.counts.green === 0}
                  title={cr.gateAllPassed ? "仅批量确认已过 Gate 的绿道项" : "前置证据 Gate 未全通过，禁用绿道全过"}
                  onClick={() => void approveGreen()}
                >
                  绿道全过
                </button>
              </div>
            </div>

            {/* 前置证据硬准入 Gate */}
            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>前置证据 Gate</span>
                <span className={clsx(styles.badge, cr.gateAllPassed ? styles.stateOk : styles.stateWarn)}>
                  {cr.gateAllPassed ? "全绿通过" : "存在阻塞项"}
                </span>
              </div>
              <div className={styles.list}>
                {cr.gates.map((g) => (
                  <div key={g.id} className={styles.row}>
                    <span className={clsx(styles.badge, g.passed ? styles.stateOk : styles.stateErr)}>
                      {g.passed ? "通过" : "未过"}
                    </span>
                    <span>
                      <strong>{g.title}</strong>：{g.detail}
                    </span>
                  </div>
                ))}
              </div>
              {cr.repoEvidences.some((r) => r.hasCrItems) && (
                <div className={styles.wrapRow}>
                  {cr.repoEvidences
                    .filter((r) => r.hasCrItems)
                    .map((r) => (
                      <span
                        key={r.repoRoot}
                        className={clsx(
                          styles.badge,
                          r.verdict === "verified"
                            ? styles.stateOk
                            : r.verdict === "staleLocalChanges" || r.verdict === "staleCommit"
                              ? styles.stateWarn
                              : styles.stateErr,
                        )}
                        title={`${r.reason}（快照 ${r.reviewedSnapshotHash}）`}
                      >
                        {r.repoName}：{r.statusLabel}
                      </span>
                    ))}
                </div>
              )}
            </div>

            {/* CR-CHECKLIST.md 分权维护栏 */}
            {cr.checklist.path && (
              <div className={styles.card}>
                <div className={styles.cardTitle}>
                  <span>airecord/CR-CHECKLIST.md（分权维护）</span>
                  <span className={styles.muted}>人工已签字 {cr.checklist.humanSignedCount} 项</span>
                </div>
                <div className={styles.wrapRow}>
                  <label className={styles.row} style={{ cursor: isReadOnly ? "not-allowed" : "pointer" }}>
                    <input
                      type="checkbox"
                      checked={cr.checklist.autoSyncEnabled}
                      disabled={isReadOnly}
                      onChange={(e) => void setChecklistSync(e.target.checked)}
                    />
                    <span>显式启用同步唯一 AUTO-STATE 区（绝不改写人工签字区）</span>
                  </label>
                  <button
                    type="button"
                    className={styles.btn}
                    disabled={isReadOnly || !cr.checklist.autoSyncEnabled}
                    onClick={() => void syncChecklistNow()}
                  >
                    立即同步
                  </button>
                  {cr.checklist.exists && (
                    <button
                      type="button"
                      className={styles.btn}
                      onClick={() => void openLocalFile(cr.checklist.path!, 1)}
                    >
                      打开清单
                    </button>
                  )}
                </div>
                {cr.checklist.readOnlyReason && <div className={styles.muted}>{cr.checklist.readOnlyReason}</div>}
                {cr.checklist.lastSyncError && <div className={styles.bannerError}>{cr.checklist.lastSyncError}</div>}
              </div>
            )}

            {/* 当前选中 CR 条目精读与操作面板 */}
            {currentCrItem && (
              <div className={styles.card} data-testid="cr-current-detail">
                <div className={styles.cardTitle}>
                  <span>
                    #{currentCrItem.orderIndex} {currentCrItem.displayTitle}
                  </span>
                  <div className={styles.row}>
                    <span className={clsx(styles.badge, laneClass(currentCrItem.lane))}>
                      {laneLabel(currentCrItem.lane)}
                    </span>
                    <span className={clsx(styles.badge, crStatusClass(currentCrItem.status))}>
                      {crStatusLabel(currentCrItem.status)}
                    </span>
                  </div>
                </div>
                <div className={styles.mono}>{currentCrItem.fullSignature}</div>
                <div className={styles.muted}>
                  {currentCrItem.repoName} / {currentCrItem.relPath} ｜ 基线 <code>{currentCrItem.baseRef}</code> ｜
                  新侧 L{currentCrItem.newStartLine ?? "-"}–{currentCrItem.newEndLine ?? "-"} / 旧侧 L
                  {currentCrItem.oldStartLine ?? "-"}–{currentCrItem.oldEndLine ?? "-"} ｜ {currentCrItem.hunkCount} 段
                  (+{currentCrItem.addedLines} -{currentCrItem.removedLines})
                </div>

                {currentCrItem.invalidationReason && (
                  <div className={styles.bannerError}>失效待复核：{currentCrItem.invalidationReason}</div>
                )}
                {currentCrItem.excludeReason && (
                  <div className={styles.muted}>排除原因：{currentCrItem.excludeReason}</div>
                )}

                <div>
                  <strong>风险依据：</strong>
                  {currentCrItem.riskReasons.join("；")}
                </div>
                {currentCrItem.checkpoints.length > 0 && (
                  <div>
                    <strong>合并检查点：</strong>
                    {currentCrItem.checkpoints.map((c, idx) => (
                      <div key={idx} className={styles.muted}>
                        • {c}
                      </div>
                    ))}
                  </div>
                )}
                {currentCrItem.evidenceRefs.length > 0 && (
                  <div className={styles.muted}>关联证据：{currentCrItem.evidenceRefs.join("；")}</div>
                )}

                {currentCrItem.issues.length > 0 && (
                  <div className={styles.list}>
                    <strong>保留问题 ({currentCrItem.issues.length})：</strong>
                    {currentCrItem.issues.map((iss) => (
                      <div key={iss.id} className={styles.muted}>
                        • [{iss.resolved ? "已关闭" : "未关闭"}] {iss.message}
                      </div>
                    ))}
                  </div>
                )}

                {currentCrItem.agentNotes.length > 0 && (
                  <div className={styles.list}>
                    <strong>Agent 回填记录 ({currentCrItem.agentNotes.length})：</strong>
                    {currentCrItem.agentNotes.map((n, idx) => (
                      <div key={idx} className={styles.muted}>
                        • [{n.agentId}
                        {n.taskId ? `/${n.taskId}` : ""}] {n.note} ({n.files.length} 文件)
                      </div>
                    ))}
                  </div>
                )}

                {!currentCrItem.canApprove && currentCrItem.approveBlockReason && (
                  <div className={styles.bannerReadOnly} role="note">
                    不可新签通过：{currentCrItem.approveBlockReason}
                  </div>
                )}

                <textarea
                  ref={actionRef}
                  className={styles.textarea}
                  defaultValue=""
                  placeholder="填写修改指令（提交到异步修改队列）、排除原因（必填）或保留问题说明…"
                  disabled={isReadOnly}
                />
                <div className={styles.wrapRow}>
                  <button
                    type="button"
                    className={clsx(styles.btn, styles.btnPrimary)}
                    disabled={isReadOnly || !currentCrItem.canApprove}
                    title={currentCrItem.approveBlockReason ?? "人工显式确认通过当前 CR 条目"}
                    onClick={() => void runCrAction(currentCrItem.itemId, "approve", false)}
                  >
                    确认通过
                  </button>
                  <button
                    type="button"
                    className={styles.btn}
                    disabled={isReadOnly}
                    onClick={() => void runCrAction(currentCrItem.itemId, "request_modify", true)}
                  >
                    要求修改（入队并继续）
                  </button>
                  <button
                    type="button"
                    className={styles.btn}
                    disabled={isReadOnly}
                    onClick={() => void runCrAction(currentCrItem.itemId, "add_issue", true)}
                  >
                    保留问题
                  </button>
                  <button
                    type="button"
                    className={clsx(styles.btn, styles.btnDanger)}
                    disabled={isReadOnly}
                    onClick={() => void runCrAction(currentCrItem.itemId, "exclude", true)}
                  >
                    排除（必填原因）
                  </button>
                  <button
                    type="button"
                    className={styles.btn}
                    onClick={() => {
                      setTab("java");
                      void traceCallChain(currentCrItem.fullSignature);
                    }}
                  >
                    查跨仓调用链
                  </button>
                </div>
              </div>
            )}

            {/* 全量 CR 清单列表 */}
            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>全覆盖 CR 清单 ({cr.items.length})</span>
              </div>
              <div className={styles.list}>
                {cr.items.map((item) => (
                  <button
                    key={item.itemId}
                    type="button"
                    className={clsx(
                      styles.clickRow,
                      currentCrItem?.itemId === item.itemId && styles.clickRowSelected,
                    )}
                    onClick={() => {
                      void setCrView(null, item.itemId);
                      jumpCrItemDiff(item);
                    }}
                  >
                    <div className={styles.grow} style={{ overflow: "hidden" }}>
                      <div>
                        <strong>#{item.orderIndex}</strong> {item.displayTitle}
                      </div>
                      <div className={styles.muted}>
                        {item.repoName}/{item.relPath} (+{item.addedLines} -{item.removedLines})
                      </div>
                    </div>
                    <span className={clsx(styles.badge, laneClass(item.lane))}>{laneLabel(item.lane)}</span>
                    <span className={clsx(styles.badge, crStatusClass(item.status))}>{crStatusLabel(item.status)}</span>
                  </button>
                ))}
              </div>
            </div>

            {/* 本地异步修改队列 */}
            {cr.modificationQueue.length > 0 && (
              <div className={styles.card}>
                <div className={styles.cardTitle}>
                  <span>本地异步修改队列 ({cr.modificationQueue.length})</span>
                </div>
                <div className={styles.list}>
                  {cr.modificationQueue.map((req) => (
                    <div key={req.requestId} className={styles.card}>
                      <div className={styles.row}>
                        <strong>{req.requestId}</strong>
                        <span className={styles.badge}>{req.status}</span>
                        <span className={styles.mono}>{req.fullSignature}</span>
                      </div>
                      <div>修改要求：{req.instruction}</div>
                      {req.writebackNote && (
                        <div className={styles.muted}>
                          Agent ({req.handledByAgent}) 回填：{req.writebackNote}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </>
        )}

        {/* TAB 4: 跨仓 Java 调用链 & 离线接口草稿 */}
        {tab === "java" && (
          <>
            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>工作区 Java 入口（HTTP / Dubbo，{javaEntries.length}）</span>
                <button type="button" className={styles.btn} disabled={javaLoading} onClick={() => void loadJavaEntries()}>
                  重新扫描
                </button>
              </div>
              {javaEntries.length === 0 ? (
                <div className={styles.muted}>未扫描到 Spring Controller 或 Dubbo Service 入口。</div>
              ) : (
                <div className={styles.list}>
                  {javaEntries.map((entry) => (
                    <div key={entry.fullSignature} className={styles.row}>
                      <span className={styles.badge}>{entry.entryKind}</span>
                      <button
                        type="button"
                        className={clsx(
                          styles.clickRow,
                          styles.grow,
                          selectedEntrySig === entry.fullSignature && styles.clickRowSelected,
                        )}
                        onClick={() => void traceCallChain(entry.fullSignature)}
                      >
                        <div className={styles.grow} style={{ overflowWrap: "anywhere" }}>
                          <strong>{entry.routeOrService}</strong>
                          <div className={styles.mono}>
                            [{entry.repoName}] {entry.fullSignature}
                          </div>
                        </div>
                      </button>
                      <button
                        type="button"
                        className={styles.btn}
                        onClick={() => void generateDraft(entry.fullSignature)}
                      >
                        生成草稿
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {callChain && (
              <div ref={callChainRef} className={styles.card}>
                <div className={styles.cardTitle}>
                  <span>跨仓调用链（防循环 · 显式列候选）</span>
                  <button
                    type="button"
                    className={styles.btn}
                    onClick={() => void generateDraft(callChain.fullSignature)}
                  >
                    生成离线请求草稿
                  </button>
                </div>
                <CallChainTree
                  node={callChain}
                  onJump={(repoRoot, filePath, line) => void openLocalFile(filePath, line, repoRoot)}
                />
              </div>
            )}

            {draft && (
              <div ref={draftRef} className={styles.card}>
                <div className={styles.cardTitle}>
                  <span>{draft.title}</span>
                  <button
                    type="button"
                    className={styles.btn}
                    onClick={() => void writeClipboardText(draft.httpDraft ?? draft.dubboDraft ?? "")}
                  >
                    复制草稿
                  </button>
                </div>
                <div className={styles.bannerNotice}>{draft.offlineNotice}</div>
                {draft.unknownFields.length > 0 && (
                  <div className={styles.bannerReadOnly}>
                    未知字段标注（需人工补齐）：
                    {draft.unknownFields.map((u, i) => (
                      <div key={i}>• {u}</div>
                    ))}
                  </div>
                )}
                {draft.httpDraft && <pre className={styles.codeBlock}>{draft.httpDraft}</pre>}
                {draft.curlDraft && <pre className={styles.codeBlock}>{draft.curlDraft}</pre>}
                {draft.dubboDraft && <pre className={styles.codeBlock}>{draft.dubboDraft}</pre>}
              </div>
            )}
          </>
        )}

        {/* TAB 5: 运行证据 & 只读归档预检 */}
        {tab === "evidence" && (
          <>
            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>本地运行证据（airecord/environments）</span>
                <span className={styles.badge}>只读 · 不联网</span>
              </div>
              {!overview?.evidence ? (
                <div className={styles.muted}>请先打开需求工作区以查看本地运行证据。</div>
              ) : (
                <>
                  <div className={styles.muted}>{overview.evidence.offlineOnlyNotice}</div>
                  {overview.evidence.missingNotice && (
                    <div className={styles.bannerReadOnly}>{overview.evidence.missingNotice}</div>
                  )}
                  {overview.evidence.repoStatuses.length > 0 && (
                    <div className={styles.list}>
                      <strong>各仓当前审查快照核验：</strong>
                      {overview.evidence.repoStatuses.map((rs) => (
                        <div key={rs.repoRoot} className={styles.card}>
                          <div className={styles.wrapRow}>
                            <strong>{rs.repoName}</strong>
                            <span
                              className={clsx(
                                styles.badge,
                                rs.verdict === "verified"
                                  ? styles.stateOk
                                  : !rs.hasCrItems
                                    ? ""
                                    : rs.verdict === "staleLocalChanges" || rs.verdict === "staleCommit"
                                      ? styles.stateWarn
                                      : styles.stateErr,
                              )}
                            >
                              {rs.statusLabel}
                            </span>
                          </div>
                          <div className={styles.mono}>快照：{rs.reviewedSnapshotHash}</div>
                          <div className={styles.muted}>{rs.reason}</div>
                          {rs.optionalNotes.map((opt, idx) => (
                            <div key={idx} className={styles.muted}>
                              • {opt}
                            </div>
                          ))}
                        </div>
                      ))}
                    </div>
                  )}
                  {overview.evidence.runs.map((run) => (
                    <div key={`${run.environment}-${run.runId}`} className={styles.card}>
                      <div className={styles.wrapRow}>
                        <strong>
                          {run.environment} / {run.runId}
                        </strong>
                        <span className={clsx(styles.badge, run.stale ? styles.stateErr : styles.stateOk)}>
                          {run.statusLabel}
                        </span>
                      </div>
                      <div className={styles.muted}>
                        归属仓库：{run.attributedRepos.length > 0 ? run.attributedRepos.join("、") : "无法归属"} ｜
                        构建版本：{run.buildVersion ?? "缺失"} ｜ 提交：{run.commitSha ?? "缺失"} ｜ 时间：
                        {run.recordedTime ?? "未知"}
                        {run.snapshotHash ? ` ｜ 快照：${run.snapshotHash}` : ""}
                      </div>
                      {run.staleReason && <div className={styles.bannerError}>{run.staleReason}</div>}
                      {run.missingCategories.length > 0 && (
                        <div className={styles.bannerReadOnly}>
                          缺少必需证据类：{run.missingCategories.join("、")}
                        </div>
                      )}
                      {run.optionalMissingCategories.length > 0 && (
                        <div className={styles.muted}>
                          可选未提供（不阻塞）：{run.optionalMissingCategories.join("、")}
                        </div>
                      )}
                      <div className={styles.list}>
                        {run.files.map((f) => (
                          <button
                            key={f.absPath}
                            type="button"
                            className={styles.clickRow}
                            onClick={() => void openLocalFile(f.absPath, 1)}
                          >
                            <span>
                              [{f.category}] {f.relPath}
                            </span>
                            <span className={styles.muted}>{f.sizeBytes}B</span>
                          </button>
                        ))}
                      </div>
                    </div>
                  ))}
                </>
              )}
            </div>

            <div className={styles.card}>
              <div className={styles.cardTitle}>
                <span>归档预检（只读 · 不执行归档/删分支）</span>
                {overview?.precheck && (
                  <span
                    className={clsx(
                      styles.badge,
                      overview.precheck.readyToArchive ? styles.stateOk : styles.stateErr,
                    )}
                  >
                    {overview.precheck.readyToArchive ? "满足归档前置条件" : "存在归档阻塞项"}
                  </span>
                )}
              </div>
              {!overview?.precheck ? (
                <div className={styles.muted}>请先打开需求工作区以运行只读归档预检。</div>
              ) : (
                <>
                  <div className={styles.muted}>{overview.precheck.readOnlyNotice}</div>
                  <div className={styles.wrapRow}>
                    <span className={styles.badge}>未完成 CR: {overview.precheck.incompleteCrCount}</span>
                    <span className={styles.badge}>待处理修改队列: {overview.precheck.pendingQueueCount}</span>
                    <span className={styles.badge}>未勾选 TODO: {overview.precheck.openTodoCount}</span>
                  </div>
                  {overview.precheck.blockers.length > 0 && (
                    <div className={styles.bannerError}>
                      阻塞原因：
                      {overview.precheck.blockers.map((b, i) => (
                        <div key={i}>• {b}</div>
                      ))}
                    </div>
                  )}
                  {overview.precheck.warnings.length > 0 && (
                    <div className={styles.bannerReadOnly}>
                      提醒项：
                      {overview.precheck.warnings.map((w, i) => (
                        <div key={i}>• {w}</div>
                      ))}
                    </div>
                  )}
                  {overview.precheck.repos.map((r) => (
                    <div key={r.repoRoot} className={styles.card}>
                      <div className={styles.row}>
                        <strong>{r.repoName}</strong>
                        <code>{r.branch ?? "detached"}</code>
                      </div>
                      <div className={styles.muted}>
                        推送：{r.pushStatus} ｜ 合入：{r.mergeStatus}
                      </div>
                      <div className={styles.muted}>
                        脏文件：{r.dirtyFiles.length} ｜ 未跟踪：{r.untrackedFiles.length}
                      </div>
                    </div>
                  ))}
                </>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function RepoPersonalDiffCard({
  repoDiff,
  customBase,
  onCustomBaseChange,
  onSelectBase,
  onClearBase,
  onOpenDiff,
}: {
  repoDiff: RepoPersonalDiff;
  customBase: string;
  onCustomBaseChange(v: string): void;
  onSelectBase(refName: string): void;
  onClearBase(): void;
  onOpenDiff(
    filePath: string,
    oldPath: string | null,
    status: RepoPersonalDiff["files"][number]["status"],
    side: string,
    line: number,
  ): void;
}) {
  const { baseInfo } = repoDiff;
  const badge = baseStatusBadge(baseInfo.status);
  return (
    <div className={styles.card}>
      <div className={styles.cardTitle}>
        <span>
          {baseInfo.repoName} ({baseInfo.branch ?? "detached"})
        </span>
        <span className={clsx(styles.badge, badge.cls)}>{badge.label}</span>
      </div>
      <div className={styles.muted}>{baseInfo.statusMessage}</div>
      <div className={styles.muted}>范围：{baseInfo.scopeDescription}</div>

      {baseInfo.attributionWarnings.length > 0 && (
        <div className={styles.bannerReadOnly}>
          归属不确定告警：
          {baseInfo.attributionWarnings.map((w, idx) => (
            <div key={idx}>• {w}</div>
          ))}
        </div>
      )}

      {/* 显式基准选择与记忆 */}
      <div className={styles.row}>
        <select
          className={clsx(styles.select, styles.grow)}
          value={customBase || baseInfo.effectiveBaseRef || ""}
          onChange={(e) => onCustomBaseChange(e.target.value)}
          aria-label={`选择 ${baseInfo.repoName} 个人基准`}
        >
          <option value="">选择候选基准…</option>
          {baseInfo.candidates.map((c) => (
            <option key={c.refName} value={c.refName}>
              {c.refName} ({c.oid.slice(0, 7)}) — {c.note}
            </option>
          ))}
        </select>
        <input
          className={styles.input}
          style={{ width: 120 }}
          value={customBase}
          onChange={(e) => onCustomBaseChange(e.target.value)}
          placeholder="或输入引用/SHA"
        />
        <button
          type="button"
          className={clsx(styles.btn, styles.btnPrimary)}
          disabled={!(customBase.trim() || baseInfo.effectiveBaseRef)}
          onClick={() => onSelectBase(customBase.trim() || baseInfo.effectiveBaseRef!)}
        >
          确认基准
        </button>
        {baseInfo.source === "userConfirmed" && (
          <button type="button" className={styles.btn} onClick={onClearBase}>
            重置
          </button>
        )}
      </div>

      {/* 汇总统计 */}
      <div className={styles.wrapRow}>
        <span className={styles.badge}>
          {repoDiff.files.length} 文件 (+{repoDiff.totalAdded} -{repoDiff.totalRemoved})
        </span>
        {repoDiff.committedCount > 0 && <span className={styles.badge}>提交 {repoDiff.committedCount}</span>}
        {repoDiff.stagedCount > 0 && <span className={styles.badge}>暂存 {repoDiff.stagedCount}</span>}
        {repoDiff.unstagedCount > 0 && <span className={styles.badge}>未暂存 {repoDiff.unstagedCount}</span>}
        {repoDiff.untrackedCount > 0 && <span className={styles.badge}>未跟踪 {repoDiff.untrackedCount}</span>}
        {repoDiff.deletedCount > 0 && <span className={styles.badge}>删除 {repoDiff.deletedCount}</span>}
        {repoDiff.renamedCount > 0 && <span className={styles.badge}>重命名 {repoDiff.renamedCount}</span>}
        {repoDiff.unsavedCount > 0 && <span className={styles.badge}>未保存 {repoDiff.unsavedCount}</span>}
      </div>

      {/* 文件与函数变更树 */}
      <div className={styles.list}>
        {repoDiff.files.map((f) => (
          <div key={f.absPath} className={styles.list}>
            <button
              type="button"
              className={styles.clickRow}
              onClick={() => onOpenDiff(f.absPath, f.oldAbsPath, f.status, f.firstTargetSide, f.firstTargetLine)}
            >
              <span className={styles.grow} style={{ overflowWrap: "anywhere" }}>
                <strong>[{f.status}]</strong>{" "}
                {f.status === "renamed" && f.oldRelPath ? `${f.oldRelPath} → ${f.relPath}` : f.relPath}
                <div className={styles.muted}>
                  {f.attribution.label}
                  {f.inStaged ? " · 暂存" : ""}
                  {f.inUnstaged ? " · 未暂存" : ""}
                  {f.inUntracked ? " · 未跟踪" : ""}
                  {f.inUnsavedBuffer ? " · 内存未保存" : ""}
                </div>
              </span>
              <span className={styles.muted}>
                +{f.addedLines} -{f.removedLines}
              </span>
            </button>
            {f.functions.length > 0 && (
              <div className={styles.treeIndent}>
                {f.functions.map((fn) => {
                  const targetLine = fn.side === "left" ? (fn.oldStartLine ?? 1) : (fn.newStartLine ?? 1);
                  return (
                    <button
                      key={fn.symbolId}
                      type="button"
                      className={styles.clickRow}
                      onClick={() => onOpenDiff(f.absPath, f.oldAbsPath, f.status, fn.side, targetLine)}
                    >
                      <span className={styles.mono}>{fn.displayName}</span>
                      <span className={styles.muted}>
                        {fn.side === "left" ? "旧" : "新"} L{targetLine} ({fn.hunkCount}段)
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}

function CallChainTree({
  node,
  onJump,
}: {
  node: CallChainNode;
  onJump(repoRoot: string, filePath: string, line: number): void;
}) {
  const badgeCls =
    node.certainty === "resolved"
      ? styles.stateOk
      : node.certainty === "ambiguousCandidates"
        ? styles.stateWarn
        : styles.stateErr;
  const certLabel =
    node.certainty === "resolved"
      ? "确定"
      : node.certainty === "ambiguousCandidates"
        ? "多候选"
        : node.certainty === "cycleDetected"
          ? "循环阻断"
          : "未解析";

  return (
    <div className={styles.list}>
      <button
        type="button"
        className={styles.clickRow}
        onClick={() => node.filePath && onJump(node.repoRoot, node.filePath, node.line)}
      >
        <div className={styles.grow}>
          <div className={styles.row}>
            <span className={clsx(styles.badge, badgeCls)}>{certLabel}</span>
            <span className={styles.muted}>{node.edgeLabel}</span>
            <span className={styles.badge}>{node.repoName}</span>
          </div>
          <div className={styles.mono}>{node.fullSignature}</div>
          {node.note && <div className={styles.muted}>{node.note}</div>}
          {node.sqlPreview && <div className={styles.mono}>SQL: {node.sqlPreview}</div>}
        </div>
        <span className={styles.muted}>L{node.line}</span>
      </button>

      {node.candidates.length > 0 && (
        <div className={styles.treeIndent}>
          {node.candidates.map((c, idx) => (
            <button
              key={`${c.fullSignature}-${idx}`}
              type="button"
              className={styles.clickRow}
              onClick={() => onJump(c.repoRoot, c.filePath, c.line)}
            >
              <span>
                <span className={clsx(styles.badge, styles.stateWarn)}>候选 {idx + 1}</span>{" "}
                <span className={styles.mono}>{c.fullSignature}</span>
                {c.detail && <div className={styles.muted}>[{c.repoName}] {c.detail}</div>}
              </span>
              <span className={styles.muted}>L{c.line}</span>
            </button>
          ))}
        </div>
      )}

      {node.children.length > 0 && (
        <div className={styles.treeIndent}>
          {node.children.map((child) => (
            <CallChainTree key={child.id} node={child} onJump={onJump} />
          ))}
        </div>
      )}
    </div>
  );
}
