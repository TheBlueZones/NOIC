// @vitest-environment jsdom
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import {
  MAX_TRACE_MINIMAP_MARKERS,
  TraceMinimap,
  deriveTraceMinimapMarkers,
} from '@/components/chain/TraceMinimap';
import { normalizeCallChain } from '@/lib/chain-model';
import type {
  ChainEntryInstance,
  ChainInstance,
  ChainInstanceId,
  ChainNodeEvidence,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';
import type { CallChainDoc, CallNode } from '@/types/dsl';

const ordinaryEvidence: ChainNodeEvidence = {
  method: { status: 'unavailable', reason: 'fixture' },
  file: { status: 'unavailable', reason: 'fixture' },
  project: { status: 'unavailable', reason: 'fixture' },
  rpc: { status: 'not_applicable' },
  table: { status: 'not_applicable' },
  sql: { status: 'not_applicable' },
  termination: { status: 'unavailable', reason: 'fixture' },
};

function semanticFixture(): {
  model: NormalizedChain;
  projection: ChainProjection;
} {
  const matched: CallNode = {
    call: 'PaymentRecordService#record',
    type: 'internal',
    file: 'PaymentRecordService.java:40-50',
    desc: 'matched audit call',
    methodHash: 'record-hash',
  };
  const terminated: CallNode = {
    call: 'PaymentCleanupService#cleanup',
    type: 'internal',
    file: 'PaymentCleanupService.java:51-60',
    desc: 'cleanup',
    methodHash: 'cleanup-hash',
  };
  const mapper: CallNode = {
    call: 'PaymentMapper#insert',
    type: 'db:insert t_payment' as CallNode['type'],
    file: 'PaymentMapper.java:20-30',
    desc: 'insert payment',
    methodHash: 'mapper-hash',
    children: [matched, terminated],
  };
  const rpc: CallNode = {
    call: 'PaymentFacade#pay',
    type: 'rpc:dubbo[payment]' as CallNode['type'],
    file: 'PaymentFacade.java:10-20',
    desc: 'pay',
    methodHash: 'rpc-hash',
    condition: {
      type: 'if',
      expression: 'accepted',
      branches: [{ label: '已受理', children: [mapper] }],
    },
  };
  const ordinary: CallNode = {
    call: 'OrderAuditService#finish',
    type: 'internal',
    file: 'OrderAuditService.java:70-80',
    desc: 'finish',
    methodHash: 'ordinary-hash',
  };
  const document: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/orders',
      handler: 'OrderController#create',
      file: 'OrderController.java:1-9',
    },
    chain: [rpc, ordinary],
  };
  const normalized = normalizeCallChain(document, { project: 'gateway' });
  const terminationId = 'r0.b0.c0.c1';
  const terminatedInstance = normalized.instancesById.get(terminationId);
  if (terminatedInstance?.kind !== 'call')
    throw new Error('termination fixture missing');
  const instancesById = new Map(normalized.instancesById);
  instancesById.set(terminationId, {
    ...terminatedInstance,
    evidence: {
      ...terminatedInstance.evidence,
      termination: {
        status: 'available',
        value: 'truncated',
        source: 'response',
      },
    },
  });
  const model: NormalizedChain = { ...normalized, instancesById };
  const matchedId = 'r0.b0.c0.c0';
  const rows = model.preorderIds.map((instanceId) => {
    const instance = model.instancesById.get(instanceId);
    if (!instance) throw new Error(`fixture instance missing: ${instanceId}`);
    return {
      instanceId,
      displayDepth: instance.depth,
      displayParentInstanceId: instance.parentInstanceId,
      expanded: instance.childInstanceIds.length > 0,
      hasChildren: instance.childInstanceIds.length > 0,
      matched: instanceId === matchedId,
      dimmed: false,
      ...(instance.kind === 'call' && instance.via.kind === 'condition'
        ? { branchLabel: instance.via.label }
        : {}),
    };
  });
  const projection: ChainProjection = {
    rows,
    visibleIds: new Set(rows.map((row) => row.instanceId)),
    matchedIds: new Set([matchedId]),
    forcedExpandedIds: new Set(),
    hiddenCount: 0,
  };
  return { model, projection };
}

function largeFixture(): {
  model: NormalizedChain;
  projection: ChainProjection;
  selectedId: string;
} {
  const selectedId = 'r5000';
  const callIds = Array.from({ length: 9_999 }, (_, index) => `r${index}`);
  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: callIds,
    depth: 0,
    sourceProject: 'gateway',
    entry: {
      type: 'http:get',
      path: '/large',
      handler: 'LargeController#run',
      file: 'LargeController.java:1-10',
    },
    evidence: ordinaryEvidence,
  };
  const instancesById = new Map<ChainInstanceId, ChainInstance>([
    ['entry', entry],
  ]);
  for (const instanceId of callIds) {
    instancesById.set(instanceId, {
      kind: 'call',
      instanceId,
      parentInstanceId: 'entry',
      childInstanceIds: [],
      depth: 1,
      methodHash: `hash-${instanceId}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `LargeService#${instanceId}`,
        type: 'internal',
        file: `LargeService.java:${instanceId.slice(1)}`,
        desc: instanceId,
        methodHash: `hash-${instanceId}`,
      },
      evidence: ordinaryEvidence,
    });
  }
  const preorderIds = ['entry', ...callIds];
  const model: NormalizedChain = {
    entry,
    roots: callIds,
    instancesById,
    preorderIds,
    instancesByMethodHash: new Map(),
  };
  const rows = preorderIds.map((instanceId, index) => ({
    instanceId,
    displayDepth: index === 0 ? 0 : 1,
    displayParentInstanceId: index === 0 ? null : 'entry',
    expanded: index === 0,
    hasChildren: index === 0,
    matched: instanceId !== 'entry' && instanceId !== selectedId,
    dimmed: false,
  }));
  const projection: ChainProjection = {
    rows,
    visibleIds: new Set(preorderIds),
    matchedIds: new Set(
      rows.filter((row) => row.matched).map((row) => row.instanceId)
    ),
    forcedExpandedIds: new Set(),
    hiddenCount: 0,
  };
  return { model, projection, selectedId };
}

describe('TraceMinimap', () => {
  it('renders semantic locators, viewport text, and locates by occurrence ID without file paths', async () => {
    const { model, projection } = semanticFixture();
    const onLocate = vi.fn();
    render(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId="r0.b0.c0"
        visibleRange={{ startIndex: 1, endIndex: 3 }}
        onLocate={onLocate}
      />
    );

    expect(
      screen.getByRole('navigation', { name: '调用链缩略轨道' })
    ).toBeInTheDocument();
    expect(screen.getByText('当前视口 2–4 / 6')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '定位入口 OrderController#create' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '定位 RPC PaymentFacade#pay' })
    ).toBeInTheDocument();
    const currentDatabaseMarker = screen.getByRole('button', {
      name: '定位当前数据库 PaymentMapper#insert',
    });
    expect(currentDatabaseMarker).toHaveAttribute('aria-current', 'true');
    expect(currentDatabaseMarker).toHaveStyle({ minHeight: '0px' });
    expect(currentDatabaseMarker).toHaveAttribute(
      'title',
      'PaymentMapper#insert'
    );
    expect(
      currentDatabaseMarker.querySelector(
        '[data-trace-minimap-shape="line"]'
      )
    ).toHaveClass('h-0.5', 'w-3', 'bg-current');
    expect(
      screen
        .getByRole('button', { name: '定位入口 OrderController#create' })
        .querySelector('[data-trace-minimap-shape="dot"]')
    ).toHaveClass('h-1.5', 'w-1.5', 'border');
    expect(
      screen.getByRole('button', { name: /搜索命中/ })
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /截断/ })).toBeInTheDocument();

    for (const marker of screen.getAllByRole('button')) {
      expect(marker.textContent).toBe('');
      expect(marker).not.toHaveTextContent('.java');
      expect(marker).toHaveStyle({ minHeight: '0px' });
    }
    const partialViewport = screen.getByTestId('trace-minimap-viewport');
    expect(partialViewport).toHaveAttribute('data-full-range', 'false');

    await userEvent.click(
      screen.getByRole('button', {
        name: '定位当前数据库 PaymentMapper#insert',
      })
    );
    expect(onLocate).toHaveBeenCalledWith('r0.b0.c0');
    expect(
      screen.queryByText('PaymentMapper.java:20-30')
    ).not.toBeInTheDocument();
  });

  it('keeps the final visible row interval within the minimap track', () => {
    const { model, projection } = semanticFixture();
    render(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId={null}
        visibleRange={{ startIndex: 3, endIndex: 5 }}
        onLocate={vi.fn()}
      />
    );

    const viewport = screen.getByTestId('trace-minimap-viewport');
    const top = Number.parseFloat(viewport.style.top);
    const height = Number.parseFloat(viewport.style.height);
    expect(top + height).toBeLessThanOrEqual(100);
    expect(top + height).toBeCloseTo(100);
  });

  it('marks only a full projected range so its viewport treatment can be hidden', () => {
    const { model, projection } = semanticFixture();
    const { rerender } = render(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId={null}
        visibleRange={{ startIndex: 0, endIndex: 5 }}
        onLocate={vi.fn()}
      />
    );

    expect(screen.getByTestId('trace-minimap-viewport')).toHaveAttribute(
      'data-full-range',
      'true'
    );
    expect(screen.getAllByRole('button').length).toBeGreaterThan(0);

    rerender(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId={null}
        visibleRange={{ startIndex: 1, endIndex: 3 }}
        onLocate={vi.fn()}
      />
    );
    expect(screen.getByTestId('trace-minimap-viewport')).toHaveAttribute(
      'data-full-range',
      'false'
    );
  });

  it('creates a current-method marker only for a selected ordinary occurrence', () => {
    const { model, projection } = semanticFixture();
    const { rerender } = render(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId={null}
        visibleRange={{ startIndex: 0, endIndex: 5 }}
        onLocate={vi.fn()}
      />
    );
    expect(
      screen.queryByRole('button', { name: /定位当前方法/ })
    ).not.toBeInTheDocument();

    rerender(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId="r1"
        visibleRange={{ startIndex: 0, endIndex: 5 }}
        onLocate={vi.fn()}
      />
    );
    expect(
      screen.getAllByRole('button', { name: /定位当前方法/ })
    ).toHaveLength(1);
    expect(
      screen.getByRole('button', {
        name: '定位当前方法 OrderAuditService#finish',
      })
    ).toHaveAttribute('aria-current', 'true');
  });

  it('classifies only typed available evidence instead of type or description text', () => {
    const { model: baseModel } = semanticFixture();
    const ordinary = baseModel.instancesById.get('r1');
    if (ordinary?.kind !== 'call') throw new Error('ordinary fixture missing');
    const misleading: ChainInstance = {
      ...ordinary,
      node: {
        ...ordinary.node,
        type: 'db:insert secret_table' as CallNode['type'],
        desc: 'RPC 数据库 截断',
      },
      evidence: ordinaryEvidence,
    };
    const entry = baseModel.entry;
    const instancesById = new Map<ChainInstanceId, ChainInstance>();
    instancesById.set('entry', { ...entry, childInstanceIds: ['r1'] });
    instancesById.set('r1', misleading);
    const model: NormalizedChain = {
      entry,
      roots: ['r1'],
      instancesById,
      preorderIds: ['entry', 'r1'],
      instancesByMethodHash: new Map(),
    };
    const projection: ChainProjection = {
      rows: [
        {
          instanceId: 'entry',
          displayDepth: 0,
          displayParentInstanceId: null,
          expanded: true,
          hasChildren: true,
          matched: false,
          dimmed: false,
        },
        {
          instanceId: 'r1',
          displayDepth: 1,
          displayParentInstanceId: 'entry',
          expanded: false,
          hasChildren: false,
          matched: false,
          dimmed: false,
        },
      ],
      visibleIds: new Set(['entry', 'r1']),
      matchedIds: new Set(),
      forcedExpandedIds: new Set(),
      hiddenCount: 0,
    };

    expect(
      deriveTraceMinimapMarkers(model, projection, null, {
        startIndex: 0,
        endIndex: 1,
      }).markers.map((marker) => marker.kind)
    ).toEqual(['entry']);
  });

  it('caps 10k markers deterministically while retaining entry, selection, viewport semantics, and endpoints', () => {
    const { model, projection, selectedId } = largeFixture();
    const visibleRange = { startIndex: 100, endIndex: 220 };
    const first = deriveTraceMinimapMarkers(
      model,
      projection,
      selectedId,
      visibleRange
    );
    const second = deriveTraceMinimapMarkers(
      model,
      projection,
      selectedId,
      visibleRange
    );

    expect(first).toEqual(second);
    expect(first.markers).toHaveLength(MAX_TRACE_MINIMAP_MARKERS);
    expect(first.omittedCount).toBe(10_000 - MAX_TRACE_MINIMAP_MARKERS);
    expect(first.markers[0]?.instanceId).toBe('entry');
    expect(first.markers.at(-1)?.instanceId).toBe('r9998');
    expect(first.markers).toContainEqual(
      expect.objectContaining({
        instanceId: selectedId,
        kind: 'selected',
        selected: true,
      })
    );
    for (
      let index = visibleRange.startIndex;
      index <= visibleRange.endIndex;
      index += 1
    ) {
      expect(first.markers.some((marker) => marker.rowIndex === index)).toBe(
        true
      );
    }

    render(
      <TraceMinimap
        model={model}
        projection={projection}
        selectedInstanceId={selectedId}
        visibleRange={visibleRange}
        onLocate={vi.fn()}
      />
    );
    expect(screen.getAllByRole('button')).toHaveLength(
      MAX_TRACE_MINIMAP_MARKERS
    );
    expect(
      screen.getByText(`已聚合 ${first.omittedCount} 个标记`)
    ).toBeInTheDocument();
  });
});
