// @vitest-environment jsdom
import { createRef } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import {
  ChainTreeView,
  type ChainTreeViewHandle,
  type ChainVisibleRange,
} from '@/components/chain/ChainTreeView';
import { normalizeCallChain } from '@/lib/chain-model';
import { deriveChainProjection } from '@/lib/chain-projection';
import type {
  ChainEntryInstance,
  ChainInstance,
  ChainInstanceId,
  ChainNodeEvidence,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';
import type { CallChainDoc, CallNode } from '@/types/dsl';

Object.defineProperties(HTMLElement.prototype, {
  offsetHeight: { configurable: true, get: () => 720 },
  offsetWidth: { configurable: true, get: () => 800 },
});

const evidence: ChainNodeEvidence = {
  method: { status: 'unavailable', reason: 'fixture' },
  file: { status: 'unavailable', reason: 'fixture' },
  project: { status: 'unavailable', reason: 'fixture' },
  rpc: { status: 'not_applicable' },
  table: { status: 'not_applicable' },
  sql: { status: 'not_applicable' },
  termination: { status: 'unavailable', reason: 'fixture' },
};

function largeModelWithTenThousandVisibleInstances(): NormalizedChain {
  const instancesById = new Map<ChainInstanceId, ChainInstance>();
  const preorderIds: ChainInstanceId[] = ['entry'];
  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: ['r0'],
    depth: 0,
    sourceProject: 'gateway',
    entry: {
      type: 'http:get',
      path: '/large',
      handler: 'LargeController#run',
      file: 'LargeController.java:10',
    },
    evidence,
  };
  instancesById.set('entry', entry);

  for (let index = 0; index < 9_999; index += 1) {
    const instanceId = `r${index}`;
    const childId = index < 9_998 ? `r${index + 1}` : undefined;
    preorderIds.push(instanceId);
    instancesById.set(instanceId, {
      kind: 'call',
      instanceId,
      parentInstanceId: index === 0 ? 'entry' : `r${index - 1}`,
      childInstanceIds: childId ? [childId] : [],
      depth: index + 1,
      methodHash: `hash-${index}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `LargeService#run${index}`,
        type: 'internal',
        file: `LargeService.java:${index + 1}`,
        desc: `row ${index}`,
        methodHash: `hash-${index}`,
      },
      evidence,
    });
  }

  return {
    entry,
    roots: ['r0'],
    instancesById,
    preorderIds,
    instancesByMethodHash: new Map(),
  };
}

function largeProjectionWithTenThousandRows(): ChainProjection {
  const rows = Array.from({ length: 10_000 }, (_, index) => {
    const instanceId = index === 0 ? 'entry' : `r${index - 1}`;
    return {
      instanceId,
      displayDepth: index,
      displayParentInstanceId:
        index === 0 ? null : index === 1 ? 'entry' : `r${index - 2}`,
      expanded: index === 0,
      hasChildren: index < 9_999,
      matched: false,
      dimmed: false,
    };
  });
  return {
    rows,
    visibleIds: new Set(rows.map((row) => row.instanceId)),
    matchedIds: new Set(),
    forcedExpandedIds: new Set(),
    hiddenCount: 0,
  };
}

function conditionalFixture(): {
  model: NormalizedChain;
  projection: ChainProjection;
} {
  const mapper: CallNode = {
    call: 'PaymentMapper#insert',
    type: 'db:insert t_payment' as CallNode['type'],
    file: 'PaymentMapper.java:30',
    desc: 'insert payment',
    methodHash: 'mapper-hash',
  };
  const cleanup: CallNode = {
    call: 'CleanupService#run',
    type: 'internal',
    file: 'CleanupService.java:40',
    desc: 'paymentmapper cleanup',
    methodHash: 'cleanup-hash',
  };
  const payment: CallNode = {
    call: 'PaymentFacade#pay',
    type: 'rpc:dubbo[payment]' as CallNode['type'],
    file: 'PaymentFacade.java:20',
    desc: 'pay',
    methodHash: 'payment-hash',
    children: [mapper, cleanup],
  };
  const root: CallNode = {
    call: 'OrderService#create',
    type: 'internal',
    file: 'OrderService.java:10',
    desc: 'create',
    methodHash: 'root-hash',
    condition: {
      type: 'if',
      expression: 'paid',
      branches: [{ label: '已支付', children: [payment] }],
    },
  };
  const document: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/orders',
      handler: 'OrderController#create',
      file: 'OrderController.java:10',
    },
    chain: [root],
  };
  const normalized = normalizeCallChain(document, { project: 'gateway' });
  const truncatedId = 'r0.b0.c0.c1';
  const truncated = normalized.instancesById.get(truncatedId);
  if (truncated?.kind !== 'call') {
    throw new Error('truncated fixture missing');
  }
  const instancesById = new Map(normalized.instancesById);
  instancesById.set(truncatedId, {
    ...truncated,
    evidence: {
      ...truncated.evidence,
      termination: {
        status: 'available',
        value: 'truncated',
        source: 'response',
      },
    },
  });
  const model: NormalizedChain = { ...normalized, instancesById };
  const projection = deriveChainProjection(model, {
    expandedIds: new Set(model.preorderIds),
    query: 'paymentmapper',
    includeTags: new Set(),
    excludeTags: new Set(),
    keyNodeOnly: false,
    keyNodeTags: new Set(),
  });
  return { model, projection };
}

describe('ChainTreeView', () => {
  it('virtualizes 10k visible rows and supports deterministic keyboard navigation', async () => {
    const onSelect = vi.fn();
    const onExpandedChange = vi.fn();
    const onVisibleRangeChange = vi.fn<(range: ChainVisibleRange) => void>();
    const treeRef = createRef<ChainTreeViewHandle>();
    render(
      <ChainTreeView
        ref={treeRef}
        model={largeModelWithTenThousandVisibleInstances()}
        projection={largeProjectionWithTenThousandRows()}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={onSelect}
        onExpandedChange={onExpandedChange}
        onVisibleRangeChange={onVisibleRangeChange}
      />
    );

    const mountedRows = screen.getAllByRole('treeitem');
    expect(mountedRows.length).toBeGreaterThan(0);
    expect(mountedRows.length).toBeLessThan(200);
    expect(onVisibleRangeChange).toHaveBeenCalled();
    const visibleRange = onVisibleRangeChange.mock.calls.at(-1)?.[0];
    expect(visibleRange?.startIndex).toBe(0);
    expect(visibleRange?.endIndex).toBeGreaterThanOrEqual(21);
    expect(visibleRange?.endIndex).toBeLessThanOrEqual(23);
    const visibleRowCount =
      (visibleRange?.endIndex ?? -1) - (visibleRange?.startIndex ?? 0) + 1;
    expect(mountedRows.length).toBeGreaterThan(visibleRowCount);
    expect(treeRef.current?.scrollToInstance).toEqual(expect.any(Function));
    expect(() => treeRef.current?.scrollToInstance('r9998')).not.toThrow();

    const tree = screen.getByRole('tree', { name: '调用链树' });
    tree.focus();
    await userEvent.keyboard('{ArrowDown}');
    expect(onSelect).toHaveBeenCalledWith('r0');
    await userEvent.keyboard('{ArrowRight}');
    expect(onExpandedChange).toHaveBeenCalledWith('r0', true);
    await userEvent.keyboard('{End}');
    expect(onSelect).toHaveBeenLastCalledWith('r9998');
    const activeDescendant = tree.getAttribute('aria-activedescendant');
    expect(
      activeDescendant === null ||
        document.getElementById(activeDescendant) !== null
    ).toBe(true);
  });

  it('emits the visible range only when the virtual range changes', () => {
    const model = largeModelWithTenThousandVisibleInstances();
    const projection = largeProjectionWithTenThousandRows();
    const firstListener = vi.fn<(range: ChainVisibleRange) => void>();
    const secondListener = vi.fn<(range: ChainVisibleRange) => void>();
    const { rerender } = render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={firstListener}
      />
    );

    expect(firstListener).toHaveBeenCalledTimes(1);
    rerender(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={secondListener}
      />
    );

    expect(secondListener).not.toHaveBeenCalled();
  });

  it('never references an offscreen tree item from aria-activedescendant', () => {
    render(
      <ChainTreeView
        model={largeModelWithTenThousandVisibleInstances()}
        projection={largeProjectionWithTenThousandRows()}
        selectedInstanceId="r9998"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    const tree = screen.getByRole('tree', { name: '调用链树' });
    const activeDescendant = tree.getAttribute('aria-activedescendant');
    expect(
      activeDescendant === null ||
        document.getElementById(activeDescendant) !== null
    ).toBe(true);
  });

  it('renders conditional hierarchy, evidence kinds, and match state', () => {
    const { model, projection } = conditionalFixture();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    expect(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    ).toHaveAttribute('aria-level', '3');
    expect(screen.getByText('已支付')).toBeInTheDocument();
    const database = screen.getByRole('treeitem', {
      name: /PaymentMapper#insert/,
    });
    expect(database).toHaveAttribute('data-node-kind', 'database');
    expect(
      database.querySelector('[data-trace-marker="evidence"]')
    ).toHaveClass('h-2', 'w-2', 'border');
    expect(database).toHaveTextContent('搜索命中');

    const truncated = screen.getByRole('treeitem', {
      name: /CleanupService#run/,
    });
    expect(
      truncated.querySelector('[data-trace-marker="risk"]')
    ).toBeInTheDocument();
    expect(truncated).toHaveTextContent('截断');
  });

  it('renders display depth as visible indentation without changing the fixed row height', () => {
    const { model, projection } = conditionalFixture();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    const entryRow = screen.getByRole('treeitem', {
      name: /OrderController#create/,
    });
    const nestedRow = screen.getByRole('treeitem', {
      name: /PaymentFacade#pay/,
    });

    expect(entryRow).toHaveStyle({ paddingLeft: '12px', height: '32px' });
    expect(nestedRow).toHaveStyle({ paddingLeft: '44px', height: '32px' });
    expect(nestedRow).toHaveAttribute('data-depth', '2');
    expect(nestedRow).toHaveClass('chain-tree-row', 'chain-tree-row--branch');
  });

  it('renders the selected row with a visible current-node label and explicit selection styling', () => {
    const { model, projection } = conditionalFixture();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="r0.b0.c0"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    const selectedRow = screen.getByRole('treeitem', { selected: true });
    expect(selectedRow).toHaveAttribute('aria-selected', 'true');
    expect(selectedRow).toHaveAttribute('data-selected', 'true');
    expect(selectedRow).toHaveAttribute('data-trace-segment', 'current');
    expect(selectedRow.querySelector('[data-trace-elbow]')).toHaveClass(
      'h-2',
      'w-2',
      'border-b',
      'border-l'
    );
    expect(
      selectedRow.querySelector('[data-trace-current-segment]')
    ).toHaveClass('h-2', 'w-0.5');
    expect(within(selectedRow).getByText('当前节点')).toBeVisible();
    expect(selectedRow).toHaveClass('chain-tree-row--selected');
  });

  it('lets pointer users expand and collapse a row through a native disclosure button', async () => {
    const { model, projection } = conditionalFixture();
    const onExpandedChange = vi.fn();
    const onSelect = vi.fn();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={onSelect}
        onExpandedChange={onExpandedChange}
        onVisibleRangeChange={vi.fn()}
      />
    );

    const disclosure = screen.getByRole('button', {
      name: '折叠 OrderController#create',
    });
    expect(disclosure.tagName).toBe('BUTTON');
    await userEvent.click(disclosure);

    expect(onExpandedChange).toHaveBeenCalledWith('entry', false);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('derives RPC and database badges only from normalized available evidence', () => {
    const { model: baseModel, projection } = conditionalFixture();
    const rpc = baseModel.instancesById.get('r0.b0.c0');
    const mapper = baseModel.instancesById.get('r0.b0.c0.c0');
    if (rpc?.kind !== 'call' || mapper?.kind !== 'call') {
      throw new Error('semantic badge fixtures missing');
    }
    const instancesById = new Map(baseModel.instancesById);
    instancesById.set(rpc.instanceId, {
      ...rpc,
      node: { ...rpc.node, type: 'internal' },
    });
    instancesById.set(mapper.instanceId, {
      ...mapper,
      node: { ...mapper.node, type: 'internal' },
    });
    const model: NormalizedChain = { ...baseModel, instancesById };

    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    expect(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    ).toHaveAttribute('data-node-kind', 'rpc');
    expect(
      screen.getByRole('treeitem', { name: /PaymentMapper#insert/ })
    ).toHaveAttribute('data-node-kind', 'database');
  });

  it('keeps each virtual row within a fixed single-line truncation boundary', () => {
    const { model, projection } = conditionalFixture();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        ide="cursor"
        onSelect={vi.fn()}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    expect(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    ).toHaveClass('h-8', 'min-h-8', 'overflow-hidden', 'whitespace-nowrap');
    expect(screen.getByTitle('PaymentFacade#pay')).toHaveClass('truncate');
  });

  it('navigates lifted conditional rows by display parent rather than normalized parent', async () => {
    const { model, projection: fullProjection } = conditionalFixture();
    const mapperRow = fullProjection.rows.find(
      (row) => row.instanceId === 'r0.b0.c0.c0'
    );
    if (!mapperRow) throw new Error('fixture mapper row missing');
    const rows = [
      fullProjection.rows[0],
      { ...fullProjection.rows[1], expanded: true },
      {
        ...mapperRow,
        displayDepth: 2,
        displayParentInstanceId: 'r0',
      },
    ];
    const projection: ChainProjection = {
      ...fullProjection,
      rows,
      visibleIds: new Set(rows.map((row) => row.instanceId)),
    };
    const onSelect = vi.fn();
    render(
      <ChainTreeView
        model={model}
        projection={projection}
        selectedInstanceId="r0"
        ide="cursor"
        onSelect={onSelect}
        onExpandedChange={vi.fn()}
        onVisibleRangeChange={vi.fn()}
      />
    );

    const tree = screen.getByRole('tree', { name: '调用链树' });
    tree.focus();
    await userEvent.keyboard('{ArrowRight}');
    expect(onSelect).toHaveBeenLastCalledWith('r0.b0.c0.c0');
    await userEvent.keyboard('{ArrowLeft}');
    expect(onSelect).toHaveBeenLastCalledWith('r0');
  });
});
