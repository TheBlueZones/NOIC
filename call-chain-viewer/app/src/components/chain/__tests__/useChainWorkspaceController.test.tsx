// @vitest-environment jsdom
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useChainWorkspaceController } from '@/components/chain/useChainWorkspaceController';
import type { CallChainDoc } from '@/types/dsl';

const first: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:post',
    path: '/orders',
    handler: 'OrderController#create',
    file: 'OrderController.java',
    methodHash: 'entry',
  },
  chain: [
    {
      call: 'SharedService#load',
      type: 'internal',
      file: 'SharedService.java:10',
      desc: 'first',
      methodHash: 'shared',
    },
    {
      call: 'SharedService#load',
      type: 'internal',
      file: 'SharedService.java:20',
      desc: 'second',
      methodHash: 'shared',
    },
  ],
};

const deep: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:get',
    path: '/deep',
    handler: 'DeepController#run',
    file: 'DeepController.java',
    methodHash: 'deep-entry-hash',
  },
  chain: [
    {
      call: 'LevelOneService#run',
      type: 'internal',
      file: 'LevelOneService.java',
      methodHash: 'level-one-hash',
      desc: '第一层调用',
      children: [
        {
          call: 'LevelTwoService#run',
          type: 'internal',
          file: 'LevelTwoService.java',
          methodHash: 'level-two-hash',
          desc: '第二层调用',
          children: [
            {
              call: 'LevelThreeService#run',
              type: 'internal',
              file: 'LevelThreeService.java',
              methodHash: 'level-three-hash',
              desc: '第三层调用',
              children: [
                {
                  call: 'DeepMapper#insert',
                  type: 'db:insert t_deep' as never,
                  file: 'DeepMapper.java',
                  methodHash: 'deep-target-hash',
                  desc: '写入深层记录',
                },
              ],
            },
          ],
        },
      ],
    },
  ],
};

function options(
  overrides: Partial<Parameters<typeof useChainWorkspaceController>[0]> = {}
) {
  return {
    documentKey: 'order',
    document: first,
    routeContext: { project: 'gateway' },
    urlState: {
      view: 'tree' as const,
      query: '',
      node: 'r1',
      nodeHash: 'shared',
      panel: undefined,
      evidence: undefined,
    },
    defaultView: 'topology' as const,
    defaultEvidence: undefined,
    initialKeyNodeTags: new Set(['db:insert']),
    onUrlPatch: vi.fn(),
    onDefaultViewChange: vi.fn(),
    onDefaultEvidenceChange: vi.fn(),
    onKeyNodeTagsChange: vi.fn(),
    ...overrides,
  };
}

describe('useChainWorkspaceController', () => {
  it('keeps a 10k normalized model stable when selection recreates equivalent route context', () => {
    const document: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:get',
        path: '/large',
        handler: 'LargeController#run',
        file: 'LargeController.java',
      },
      chain: Array.from({ length: 10_000 }, (_, index) => ({
        call: `LargeService#run${index}`,
        type: 'internal' as const,
        file: `LargeService.java:${index + 1}`,
        desc: `row ${index}`,
        methodHash: `hash-${index}`,
      })),
    };
    const input = options({
      documentKey: 'large',
      document,
      urlState: {
        query: '',
        view: 'tree',
        node: 'r9999',
        nodeHash: 'hash-9999',
        panel: undefined,
      },
    });
    const { result } = renderHook(() =>
      useChainWorkspaceController({
        ...input,
        routeContext: { project: 'gateway', uri: '/large' },
      })
    );
    const initialModel = result.current.model;

    act(() => result.current.selectInstance('r0'));

    expect(result.current.model).toBe(initialModel);
    expect(result.current.selectedInstanceId).toBe('r0');
  });

  it('restores an exact occurrence and emits shared view/selection state', () => {
    const input = options();
    const { result } = renderHook(() => useChainWorkspaceController(input));
    expect(result.current.selectedInstanceId).toBe('r1');
    act(() => result.current.setView('topology'));
    act(() => result.current.selectInstance('r0'));
    expect(input.onDefaultViewChange).toHaveBeenCalledWith('topology');
    expect(input.onUrlPatch).toHaveBeenCalledWith({
      node: 'r0',
      nodeHash: 'shared',
    });
  });

  it('expands every ancestor before exposing a deep URL occurrence', () => {
    const input = options({
      documentKey: 'deep',
      document: deep,
      urlState: {
        query: '',
        view: 'tree',
        node: 'r0.c0.c0.c0',
        nodeHash: 'deep-target-hash',
        panel: undefined,
        evidence: undefined,
      },
    });
    const { result } = renderHook(() => useChainWorkspaceController(input));

    expect(result.current.selectedInstanceId).toBe('r0.c0.c0.c0');
    expect(result.current.expandedIds).toEqual(
      new Set(['entry', 'r0', 'r0.c0', 'r0.c0.c0'])
    );
    expect(result.current.projection.visibleIds).toContain('r0.c0.c0.c0');
  });

  it('wraps query matches and keeps tag sets immutable', () => {
    const input = options();
    const { result } = renderHook(() => useChainWorkspaceController(input));
    act(() => result.current.setQuery('shared'));
    act(() => result.current.goToNextMatch());
    expect(result.current.selectedInstanceId).toBe('r1');
    const tags = new Set(['rpc:dubbo']);
    act(() => result.current.setKeyNodeTags(tags));
    tags.add('db:insert');
    expect(result.current.keyNodeTags).toEqual(new Set(['rpc:dubbo']));
  });

  it('keeps model and investigation state while view and evidence layout change', () => {
    const input = options();
    const { result } = renderHook(() => useChainWorkspaceController(input));
    const model = result.current.model;

    act(() => result.current.setQuery('shared'));
    act(() => result.current.setIncludeTags(new Set(['rpc:dubbo'])));
    act(() => result.current.setExpanded('r0', true));
    act(() => result.current.setEvidence('pinned'));
    act(() => result.current.setView('topology'));

    expect(result.current.model).toBe(model);
    expect(result.current.evidence).toBe('pinned');
    expect(result.current.query).toBe('shared');
    expect(result.current.includeTags).toEqual(new Set(['rpc:dubbo']));
    expect(result.current.expandedIds).toContain('r0');
    expect(input.onUrlPatch).toHaveBeenCalledWith({ evidence: 'pinned' });
    expect(input.onDefaultEvidenceChange).toHaveBeenCalledWith('pinned');
  });

  it('gives valid URL evidence precedence over the default preference', () => {
    const input = options();
    const { result, rerender } = renderHook(
      (props) => useChainWorkspaceController(props),
      { initialProps: input }
    );

    rerender({
      ...input,
      urlState: { ...input.urlState, evidence: 'pinned' },
    });

    expect(result.current.evidence).toBe('pinned');
  });

  it('does not re-pin evidence when a delayed unchanged preference arrives', () => {
    const input = options({ defaultEvidence: 'pinned' });
    const { result, rerender } = renderHook(
      (props) => useChainWorkspaceController(props),
      { initialProps: input }
    );
    expect(result.current.evidence).toBe('pinned');

    act(() => result.current.setEvidence(undefined));
    rerender({ ...input, defaultEvidence: 'pinned' });

    expect(result.current.evidence).toBeUndefined();
  });

  it('clears evidence when URL state changes, then initializes a new document once', () => {
    const input = options({
      urlState: { ...options().urlState, evidence: 'pinned' },
    });
    const { result, rerender } = renderHook(
      (props) => useChainWorkspaceController(props),
      { initialProps: input }
    );
    expect(result.current.evidence).toBe('pinned');

    rerender({
      ...input,
      urlState: { ...input.urlState, evidence: undefined },
    });
    expect(result.current.evidence).toBeUndefined();

    rerender({
      ...input,
      documentKey: 'other',
      document: { ...first, chain: [] },
      urlState: { ...input.urlState, evidence: undefined },
      defaultEvidence: 'pinned',
    });
    expect(result.current.evidence).toBe('pinned');
  });

  it('resets stale state when the document identity changes', () => {
    const input = options();
    const { result, rerender } = renderHook(
      (props) => useChainWorkspaceController(props),
      { initialProps: input }
    );
    act(() => {
      result.current.setQuery('shared');
      result.current.setPanel('yaml');
    });
    rerender({
      ...input,
      documentKey: 'other',
      document: { ...first, chain: [] },
      urlState: { query: '', view: 'tree' },
    });
    expect(result.current.query).toBe('');
    expect(result.current.panel).toBeUndefined();
    expect(result.current.projection.rows.map((row) => row.instanceId)).toEqual(
      ['entry']
    );
  });

  it('updates only summary after a successful request and keeps the selected occurrence usable', async () => {
    const input = options();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ success: true, summary: '订单链路摘要' }),
    });
    vi.stubGlobal('fetch', fetchMock);
    const { result } = renderHook(() => useChainWorkspaceController(input));
    const originalModel = result.current.model;

    await act(async () => {
      await result.current.generateSummary();
    });

    expect(fetchMock).toHaveBeenCalledWith('/api/summary', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ chain: first }),
    });
    expect(result.current.document.summary).toBe('订单链路摘要');
    expect(result.current.selectedInstanceId).toBe('r1');
    expect(result.current.model).not.toBe(originalModel);
    expect(result.current.projection.rows.map((row) => row.instanceId)).toContain('r1');
  });

  it('surfaces a failed summary request without making the selected occurrence unavailable', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: false,
      json: async () => ({ error: '摘要服务暂不可用' }),
    }));
    const { result } = renderHook(() => useChainWorkspaceController(options()));
    const originalDocument = result.current.document;
    const originalModel = result.current.model;

    await act(async () => {
      await result.current.generateSummary();
    });

    expect(result.current.summaryError).toContain('摘要服务暂不可用');
    expect(result.current.document).toBe(originalDocument);
    expect(result.current.model).toBe(originalModel);
    expect(result.current.selectedInstance?.instanceId).toBe('r1');
  });
});
