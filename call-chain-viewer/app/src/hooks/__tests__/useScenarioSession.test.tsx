// @vitest-environment jsdom

import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useScenarioSession } from '@/hooks/useScenarioSession';
import type { ExecutionTrace } from '@/types/code-logic';

const TRACE: ExecutionTrace = {
  kind: 'execution_trace',
  schemaVersion: 1,
  id: 'trace:1',
  snapshotId: 'snapshot:order-processing',
  semanticRevision: 'r1',
  behaviorModelId: 'behavior:order-processing',
  scenarioId: 'scenario:bash-approved',
  origin: 'PYTHON_SEMANTIC_SURROGATE',
  events: [
    { id: 'event:1', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:ctrl:savePublishing' },
    {
      id: 'event:2',
      seq: 2,
      kind: 'CALL',
      methodId: 'method:ctrl:savePublishing',
      statementId: 'st:ctrl:call-1',
      callSiteId: 'cs:ctrl:checkUserLogin',
    },
    { id: 'event:3', seq: 3, kind: 'METHOD_EXIT', methodId: 'method:ctrl:savePublishing' },
  ],
  outcome: { kind: 'RETURNED' },
  coverage: {
    methodIds: ['method:ctrl:savePublishing'],
    controlNodeIds: [],
    controlEdgeIds: [],
    callSiteIds: ['cs:ctrl:checkUserLogin'],
    relationIds: [],
  },
};

function runResponse(trace: ExecutionTrace, scenarioId = 'scenario:bash-approved') {
  return new Response(
    JSON.stringify({ snapshotId: 'snapshot:order-processing', scenarioId, trace })
  );
}

function codeLogicRequests(fetchMock: ReturnType<typeof vi.fn>) {
  return fetchMock.mock.calls.filter(([input]) =>
    String(input).startsWith('/api/code-logic')
  );
}

function hookOptions(overrides: Record<string, unknown> = {}) {
  return {
    snapshotId: 'order-processing',
    scenarios: [
      { id: 'scenario:bash-approved', name: 'bash-approved' },
      { id: 'scenario:mr-approved', name: 'mr-approved' },
    ],
    onUrlPatch: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('useScenarioSession', () => {
  it('fetches the projection once per snapshot and keeps it across view switches', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ snapshotId: 'snapshot:order-processing' }))
    );
    vi.stubGlobal('fetch', fetchMock);
    const options = hookOptions();
    const { result, rerender } = renderHook((props) =>
      useScenarioSession(props), { initialProps: options });

    await act(async () => {
      await result.current.loadProjection();
    });
    expect(
      fetchMock.mock.calls.filter(([input]) =>
        String(input).includes('/api/code-logic?snapshot=order-processing')
      )
    ).toHaveLength(1);
    const projection = result.current.projection;

    rerender({ ...options });
    rerender({ ...options });
    expect(result.current.projection).toBe(projection);
    expect(
      fetchMock.mock.calls.filter(([input]) =>
        String(input).includes('/api/code-logic?snapshot=')
      )
    ).toHaveLength(1);
  });

  it('runs a scenario, exposes the outcome and executed statements, and never patches the URL', async () => {
    const fetchMock = vi.fn().mockResolvedValue(runResponse(TRACE));
    vi.stubGlobal('fetch', fetchMock);
    const options = hookOptions();
    const { result } = renderHook(() => useScenarioSession(options));

    await act(async () => {
      result.current.selectScenario('scenario:bash-approved');
    });
    await act(async () => {
      await result.current.runScenario();
    });

    expect(result.current.runState).toBe('complete');
    expect(result.current.trace?.outcome).toEqual({ kind: 'RETURNED' });
    expect(result.current.executedStatementIds.has('st:ctrl:call-1')).toBe(true);
    expect(result.current.playheadInstanceId).toBeNull();
    expect(codeLogicRequests(fetchMock)).toHaveLength(1);
    const [url, init] = codeLogicRequests(fetchMock)[0] as [string, RequestInit];
    expect(url).toBe('/api/code-logic/run');
    expect(init.method).toBe('POST');
    expect(JSON.parse(String(init.body))).toMatchObject({
      snapshot: 'order-processing',
      scenarioId: 'scenario:bash-approved',
    });
    expect(options.onUrlPatch).not.toHaveBeenCalled();
  });

  it('marks a completed run stale when scenario selection changes afterwards', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(runResponse(TRACE)));
    const { result } = renderHook(() => useScenarioSession(hookOptions()));

    await act(async () => {
      result.current.selectScenario('scenario:bash-approved');
    });
    await act(async () => {
      await result.current.runScenario();
    });
    expect(result.current.runState).toBe('complete');

    await act(async () => {
      result.current.selectScenario('scenario:mr-approved');
    });
    expect(result.current.runState).toBe('stale');
    expect(result.current.trace?.scenarioId).toBe('scenario:bash-approved');
  });

  it('advances the transient playhead through automatic playback without URL patches', async () => {
    vi.useFakeTimers();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(runResponse(TRACE)));
    const options = hookOptions();
    const { result } = renderHook(() => useScenarioSession(options));

    await act(async () => {
      result.current.selectScenario('scenario:bash-approved');
    });
    await act(async () => {
      await result.current.runScenario();
    });
    act(() => {
      result.current.startPlayback();
    });
    expect(result.current.playheadInstanceId).toBe('method:ctrl:savePublishing');

    act(() => {
      vi.advanceTimersByTime(400);
    });
    expect(result.current.playheadInstanceId).toBe('method:ctrl:savePublishing');
    expect(options.onUrlPatch).not.toHaveBeenCalled();

    act(() => {
      result.current.stopPlayback();
    });
  });

  it('resets run results and the playhead', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(runResponse(TRACE)));
    const { result } = renderHook(() => useScenarioSession(hookOptions()));

    await act(async () => {
      result.current.selectScenario('scenario:bash-approved');
    });
    await act(async () => {
      await result.current.runScenario();
    });
    act(() => {
      result.current.resetRun();
    });

    expect(result.current.runState).toBe('idle');
    expect(result.current.trace).toBeNull();
    expect(result.current.executedStatementIds.size).toBe(0);
    expect(result.current.playheadInstanceId).toBeNull();
  });

  it('surfaces a failed run without fabricating an outcome', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ error: { code: 'scenario-run-failed', message: '执行失败' } }), {
          status: 500,
        })
      )
    );
    const { result } = renderHook(() => useScenarioSession(hookOptions()));

    await act(async () => {
      result.current.selectScenario('scenario:bash-approved');
    });
    await act(async () => {
      await result.current.runScenario();
    });

    expect(result.current.runState).toBe('error');
    expect(result.current.error).toBeTruthy();
    expect(result.current.trace).toBeNull();
  });
});
