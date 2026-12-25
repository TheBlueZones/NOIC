'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ExecutionTrace, Scenario } from '@/types/code-logic';

export interface CodeLogicProjection {
  snapshotId: string;
  scenarios: Scenario[];
}

export interface UseScenarioSessionOptions {
  snapshotId: string;
  scenarios: readonly { id: string; name: string }[];
  onUrlPatch?: (patch: Record<string, string | null>) => void;
  playbackIntervalMs?: number;
}

export type ScenarioRunState = 'idle' | 'running' | 'complete' | 'stale' | 'error';

export interface ScenarioSession {
  projection: CodeLogicProjection | null;
  projectionLoading: boolean;
  projectionError: string | null;
  loadProjection: () => Promise<void>;
  scenarioId: string | null;
  selectScenario: (scenarioId: string | null) => void;
  runScenario: () => Promise<void>;
  resetRun: () => void;
  runState: ScenarioRunState;
  trace: ExecutionTrace | null;
  error: string | null;
  executedStatementIds: ReadonlySet<string>;
  playheadInstanceId: string | null;
  playheadStatementId: string | null;
  playheadCallSiteId: string | null;
  startPlayback: () => void;
  stopPlayback: () => void;
}

const DEFAULT_PLAYBACK_INTERVAL_MS = 400;

const EMPTY_STATEMENTS: ReadonlySet<string> = new Set();

function statementIdsOf(trace: ExecutionTrace | null): ReadonlySet<string> {
  if (!trace) return EMPTY_STATEMENTS;
  const ids = new Set<string>();
  for (const event of trace.events) {
    const statementId = (event as { statementId?: string }).statementId;
    if (statementId) ids.add(statementId);
  }
  return ids;
}

export function useScenarioSession(
  options: UseScenarioSessionOptions
): ScenarioSession {
  const { snapshotId } = options;
  const playbackIntervalMs =
    options.playbackIntervalMs ?? DEFAULT_PLAYBACK_INTERVAL_MS;

  const [projection, setProjection] = useState<CodeLogicProjection | null>(null);
  const [projectionLoading, setProjectionLoading] = useState(false);
  const [projectionError, setProjectionError] = useState<string | null>(null);
  const [scenarioId, setScenarioId] = useState<string | null>(null);
  const [runState, setRunState] = useState<ScenarioRunState>('idle');
  const [trace, setTrace] = useState<ExecutionTrace | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playheadIndex, setPlayheadIndex] = useState<number | null>(null);

  const loadedSnapshotRef = useRef<string | null>(null);
  const projectionPromiseRef = useRef<Promise<void> | null>(null);
  const runTokenRef = useRef(0);
  const playbackTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const stopPlayback = useCallback(() => {
    if (playbackTimerRef.current !== null) {
      clearInterval(playbackTimerRef.current);
      playbackTimerRef.current = null;
    }
  }, []);

  useEffect(() => () => stopPlayback(), [stopPlayback]);

  useEffect(() => {
    if (loadedSnapshotRef.current !== snapshotId) {
      stopPlayback();
      setProjection(null);
      setProjectionError(null);
      setScenarioId(null);
      setRunState('idle');
      setTrace(null);
      setError(null);
      setPlayheadIndex(null);
    }
  }, [snapshotId, stopPlayback]);

  const loadProjection = useCallback(async () => {
    if (loadedSnapshotRef.current === snapshotId) return;
    if (projectionPromiseRef.current) return projectionPromiseRef.current;
    setProjectionLoading(true);
    setProjectionError(null);
    const promise = (async () => {
      try {
        const response = await fetch(
          `/api/code-logic?snapshot=${encodeURIComponent(snapshotId)}`
        );
        const payload: unknown = await response.json().catch(() => null);
        if (!response.ok || payload === null || typeof payload !== 'object') {
          const message =
            payload !== null &&
            typeof payload === 'object' &&
            'error' in payload &&
            typeof (payload.error as { message?: unknown })?.message === 'string'
              ? (payload.error as { message: string }).message
              : '代码逻辑投影加载失败';
          throw new Error(message);
        }
        const body = payload as CodeLogicProjection;
        loadedSnapshotRef.current = snapshotId;
        setProjection(body);
      } catch (loadError) {
        setProjectionError(
          loadError instanceof Error ? loadError.message : '代码逻辑投影加载失败'
        );
      } finally {
        projectionPromiseRef.current = null;
        setProjectionLoading(false);
      }
    })();
    projectionPromiseRef.current = promise;
    return promise;
  }, [snapshotId]);

  const selectScenario = useCallback(
    (next: string | null) => {
      setScenarioId(next);
      setRunState((current) =>
        current === 'complete' || current === 'error' ? 'stale' : current
      );
    },
    []
  );

  const runScenario = useCallback(async () => {
    if (!scenarioId) return;
    const token = runTokenRef.current + 1;
    runTokenRef.current = token;
    stopPlayback();
    setPlayheadIndex(null);
    setRunState('running');
    setError(null);
    try {
      const response = await fetch('/api/code-logic/run', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ snapshot: snapshotId, scenarioId }),
      });
      const payload: unknown = await response.json().catch(() => null);
      if (token !== runTokenRef.current) return;
      const body = payload as { trace?: ExecutionTrace } | null;
      if (!response.ok || !body || typeof body !== 'object' || !body.trace) {
        throw new Error('场景执行失败');
      }
      setTrace(body.trace);
      setRunState('complete');
    } catch (runError) {
      if (token !== runTokenRef.current) return;
      setTrace(null);
      setRunState('error');
      setError(runError instanceof Error ? runError.message : '场景执行失败');
    }
  }, [scenarioId, snapshotId, stopPlayback]);

  const resetRun = useCallback(() => {
    runTokenRef.current += 1;
    stopPlayback();
    setTrace(null);
    setError(null);
    setRunState('idle');
    setPlayheadIndex(null);
  }, [stopPlayback]);

  const startPlayback = useCallback(() => {
    if (!trace || trace.events.length === 0) return;
    stopPlayback();
    setPlayheadIndex(0);
    // 播放到结尾时停在最后一个带语句的事件上，保持播放头指向有意义的语句行
    // （METHOD_ENTER/METHOD_EXIT 等帧事件没有对应伪代码语句）。
    let lastStatementIndex: number | null = null;
    for (const [index, event] of trace.events.entries()) {
      if ((event as { statementId?: string }).statementId) {
        lastStatementIndex = index;
      }
    }
    playbackTimerRef.current = setInterval(() => {
      setPlayheadIndex((current) => {
        if (current === null) return current;
        const next = current + 1;
        if (next >= trace.events.length) {
          if (playbackTimerRef.current !== null) {
            clearInterval(playbackTimerRef.current);
            playbackTimerRef.current = null;
          }
          return lastStatementIndex ?? trace.events.length - 1;
        }
        return next;
      });
    }, playbackIntervalMs);
  }, [playbackIntervalMs, stopPlayback, trace]);

  const playheadEvent =
    trace && playheadIndex !== null ? trace.events[playheadIndex] : undefined;

  const executedStatementIds = useMemo(() => statementIdsOf(trace), [trace]);

  return {
    projection,
    projectionLoading,
    projectionError,
    loadProjection,
    scenarioId,
    selectScenario,
    runScenario,
    resetRun,
    runState,
    trace,
    error,
    executedStatementIds,
    playheadInstanceId: playheadEvent?.methodId ?? null,
    playheadStatementId:
      (playheadEvent as { statementId?: string } | undefined)?.statementId ??
      null,
    playheadCallSiteId:
      (playheadEvent as { callSiteId?: string } | undefined)?.callSiteId ??
      null,
    startPlayback,
    stopPlayback,
  };
}
