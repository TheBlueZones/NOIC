'use client';

import type { ExecutionOutcome } from '@/types/code-logic';
import type { ScenarioRunState } from '@/hooks/useScenarioSession';

export interface ScenarioControlsProps {
  scenarios: readonly { id: string; name: string }[];
  scenarioId: string | null;
  runState: ScenarioRunState;
  outcome: ExecutionOutcome | null;
  error: string | null;
  playing: boolean;
  onSelectScenario: (scenarioId: string | null) => void;
  onRun: () => void;
  onReset: () => void;
  onPlay: () => void;
  onStop: () => void;
}

function outcomeText(outcome: ExecutionOutcome): string {
  switch (outcome.kind) {
    case 'RETURNED':
      return `正常返回${outcome.value !== undefined ? `：${JSON.stringify(outcome.value)}` : ''}`;
    case 'THREW':
      return `抛出异常：${outcome.errorType}`;
    case 'UNSTUBBED_BOUNDARY':
      return `未打桩的外部边界：${outcome.callSiteId}`;
    case 'MISSING_BRANCH_OVERRIDE':
      return `缺少分支选择：${outcome.controlNodeId}`;
    case 'LIMIT_REACHED':
      return `达到执行上限：${outcome.limit}`;
    case 'MODEL_ERROR':
      return `模型错误：${outcome.code}`;
  }
}

const OUTCOME_KIND_LABELS: Record<ExecutionOutcome['kind'], string> = {
  RETURNED: '正常返回',
  THREW: '抛出异常',
  UNSTUBBED_BOUNDARY: '未打桩边界',
  MISSING_BRANCH_OVERRIDE: '缺少分支选择',
  LIMIT_REACHED: '达到上限',
  MODEL_ERROR: '模型错误',
};

export function ScenarioControls({
  scenarios,
  scenarioId,
  runState,
  outcome,
  error,
  playing,
  onSelectScenario,
  onRun,
  onReset,
  onPlay,
  onStop,
}: ScenarioControlsProps): React.JSX.Element {
  const running = runState === 'running';
  const hasTrace = runState === 'complete' || runState === 'stale';

  return (
    <section
      aria-label="场景控制"
      className="flex flex-wrap items-center gap-2 border-b border-[var(--border)] px-3 py-2 text-xs"
    >
      <label className="flex items-center gap-2">
        <span className="text-[var(--muted)]">场景</span>
        <select
          aria-label="选择场景"
          value={scenarioId ?? ''}
          onChange={(event) => onSelectScenario(event.target.value || null)}
          className="rounded border border-[var(--border)] bg-[var(--surface)] px-2 py-1"
        >
          <option value="">未选择</option>
          {scenarios.map((scenario) => (
            <option key={scenario.id} value={scenario.id}>
              {scenario.name}
            </option>
          ))}
        </select>
      </label>
      <button
        type="button"
        disabled={!scenarioId || running}
        onClick={onRun}
        className="rounded border border-[var(--border)] px-2 py-1 disabled:cursor-not-allowed disabled:opacity-50"
      >
        {running ? '执行中…' : '运行场景'}
      </button>
      <button
        type="button"
        disabled={runState === 'idle' || running}
        onClick={onReset}
        className="rounded border border-[var(--border)] px-2 py-1 disabled:cursor-not-allowed disabled:opacity-50"
      >
        重置
      </button>
      <button
        type="button"
        disabled={!hasTrace || playing}
        onClick={onPlay}
        className="rounded border border-[var(--border)] px-2 py-1 disabled:cursor-not-allowed disabled:opacity-50"
      >
        播放
      </button>
      <button
        type="button"
        disabled={!playing}
        onClick={onStop}
        className="rounded border border-[var(--border)] px-2 py-1 disabled:cursor-not-allowed disabled:opacity-50"
      >
        停止
      </button>
      {running ? (
        <span role="status" className="text-[var(--muted)]">
          正在执行场景…
        </span>
      ) : null}
      {runState === 'stale' ? (
        <span role="status" data-run-state="stale" className="text-amber-500">
          场景输入已变化，结果已过期
        </span>
      ) : null}
      {runState === 'complete' ? (
        <span data-run-state="complete" className="hidden" />
      ) : null}
      {runState === 'error' && error ? (
        <span role="alert" className="text-[var(--risk)]">
          {error}
        </span>
      ) : null}
      {hasTrace && outcome ? (
        <span
          role="status"
          data-outcome-kind={outcome.kind}
          aria-label={`执行结果：${OUTCOME_KIND_LABELS[outcome.kind]}`}
          className="text-[var(--text)]"
        >
          {outcomeText(outcome)}
        </span>
      ) : null}
    </section>
  );
}
