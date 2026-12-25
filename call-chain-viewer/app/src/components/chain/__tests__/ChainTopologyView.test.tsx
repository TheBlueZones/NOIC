// @vitest-environment jsdom
import type { ReactNode } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ChainTopologyView } from '@/components/chain/ChainTopologyView';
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

vi.mock('@xyflow/react', () => ({
  ReactFlow: ({
    nodes,
    edges,
    nodeTypes,
    nodesDraggable,
    nodesConnectable,
    fitView,
    minZoom,
    maxZoom,
    children,
    onNodeClick,
  }: {
    nodes: Array<{
      id: string;
      type?: string;
      data: {
        label: string;
        selected: boolean;
        kind: 'entry' | 'method' | 'rpc' | 'database';
        termination?: 'cycle' | 'truncated';
      };
    }>;
    edges: Array<{
      id: string;
      source: string;
      target: string;
      className?: string;
      markerEnd?: unknown;
    }>;
    nodeTypes?: Record<string, unknown>;
    nodesDraggable?: boolean;
    nodesConnectable?: boolean;
    fitView?: boolean;
    minZoom?: number;
    maxZoom?: number;
    children?: ReactNode;
    onNodeClick: (_event: unknown, node: { id: string }) => void;
  }) => (
    <div
      data-testid="react-flow"
      data-node-count={nodes.length}
      data-edge-count={edges.length}
      data-custom-node={String(Boolean(nodeTypes?.chainTopology))}
      data-nodes-draggable={String(nodesDraggable)}
      data-nodes-connectable={String(nodesConnectable)}
      data-fit-view={String(fitView)}
      data-min-zoom={minZoom}
      data-max-zoom={maxZoom}
    >
      {children}
      {nodes.map((node) => (
        <button
          key={node.id}
          type="button"
          data-node-id={node.id}
          data-node-type={node.type}
          data-selected={String(node.data.selected)}
          data-topology-kind={node.data.kind}
          data-termination={node.data.termination}
          onClick={() => onNodeClick({}, node)}
        >
          {node.data.label}
        </button>
      ))}
      {edges.map((edge) => (
        <span
          key={edge.id}
          data-testid="flow-edge"
          data-edge-id={edge.id}
          data-source={edge.source}
          data-target={edge.target}
          data-edge-class={edge.className}
          data-has-marker={String(Boolean(edge.markerEnd))}
        />
      ))}
    </div>
  ),
  ReactFlowProvider: ({ children }: { children: ReactNode }) => (
    <div data-testid="react-flow-provider">{children}</div>
  ),
  ViewportPortal: ({ children }: { children: ReactNode }) => children,
  Background: ({ gap, size }: { gap: number; size: number }) => (
    <span data-testid="react-flow-background" data-gap={gap} data-size={size} />
  ),
  Controls: ({ showInteractive }: { showInteractive: boolean }) => (
    <span
      data-testid="react-flow-controls"
      data-show-interactive={String(showInteractive)}
    />
  ),
}));

const ordinaryEvidence: ChainNodeEvidence = {
  method: { status: 'unavailable', reason: 'fixture' },
  file: { status: 'unavailable', reason: 'fixture' },
  project: { status: 'unavailable', reason: 'fixture' },
  rpc: { status: 'not_applicable' },
  table: { status: 'not_applicable' },
  sql: { status: 'not_applicable' },
  termination: { status: 'unavailable', reason: 'fixture' },
};

function projectionFor(model: NormalizedChain): ChainProjection {
  const rows = model.preorderIds.map((instanceId) => {
    const instance = model.instancesById.get(instanceId);
    if (!instance) throw new Error(`missing fixture instance ${instanceId}`);
    return {
      instanceId,
      displayDepth: instance.depth,
      displayParentInstanceId: instance.parentInstanceId,
      expanded: instance.childInstanceIds.length > 0,
      hasChildren: instance.childInstanceIds.length > 0,
      matched: false,
      dimmed: false,
      ...(instance.kind === 'call' && instance.via.kind === 'condition'
        ? { branchLabel: instance.via.label }
        : {}),
    };
  });
  return {
    rows,
    visibleIds: new Set(model.preorderIds),
    matchedIds: new Set(),
    forcedExpandedIds: new Set(),
    hiddenCount: 0,
  };
}

function topologyFixture(): {
  model: NormalizedChain;
  projection: ChainProjection;
} {
  const mapper: CallNode = {
    call: 'PaymentMapper#insert',
    type: 'db:insert t_payment' as CallNode['type'],
    file: 'PaymentMapper.java:30-40',
    desc: 'insert payment',
    methodHash: 'mapper-hash',
  };
  const rpc: CallNode = {
    call: 'PaymentFacade#pay',
    type: 'rpc:dubbo[payment]' as CallNode['type'],
    file: 'PaymentFacade.java:20-30',
    desc: 'pay',
    funcDesc: '支付',
    methodHash: 'rpc-hash',
    children: [mapper],
  };
  const root: CallNode = {
    call: 'OrderService#create',
    type: 'internal',
    file: 'OrderService.java:10-20',
    desc: 'create order',
    methodHash: 'root-hash',
    condition: {
      type: 'if',
      expression: 'paid',
      branches: [{ label: '已支付', children: [rpc] }],
    },
  };
  const document: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/orders',
      handler: 'OrderController#create',
      file: 'OrderController.java:1-10',
    },
    chain: [root],
  };
  const model = normalizeCallChain(document, { project: 'gateway' });
  return { model, projection: projectionFor(model) };
}

function withTerminationEvidence(
  model: NormalizedChain,
  instanceId: ChainInstanceId,
  termination: 'cycle' | 'truncated'
): NormalizedChain {
  const instance = model.instancesById.get(instanceId);
  if (!instance) throw new Error(`missing fixture instance ${instanceId}`);
  const instancesById = new Map(model.instancesById);
  instancesById.set(instanceId, {
    ...instance,
    evidence: {
      ...instance.evidence,
      termination: { status: 'available', value: termination, source: 'response' },
    },
  });
  return { ...model, instancesById };
}

function largeFixture(callCount: number): {
  model: NormalizedChain;
  projection: ChainProjection;
} {
  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: callCount > 0 ? ['r0'] : [],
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
  const preorderIds: ChainInstanceId[] = ['entry'];
  for (let index = 0; index < callCount; index += 1) {
    const instanceId = `r${index}`;
    preorderIds.push(instanceId);
    instancesById.set(instanceId, {
      kind: 'call',
      instanceId,
      parentInstanceId: index === 0 ? 'entry' : `r${index - 1}`,
      childInstanceIds: index + 1 < callCount ? [`r${index + 1}`] : [],
      depth: index + 1,
      methodHash: `hash-${index}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `LargeService#run${index}`,
        type: 'internal',
        file: `LargeService.java:${index}`,
        desc: `row ${index}`,
        methodHash: `hash-${index}`,
      },
      evidence: ordinaryEvidence,
    });
  }
  const model: NormalizedChain = {
    entry,
    roots: entry.childInstanceIds,
    instancesById,
    preorderIds,
    instancesByMethodHash: new Map(),
  };
  return { model, projection: projectionFor(model) };
}

describe('ChainTopologyView', () => {
  it('maps occurrence IDs to controlled custom nodes, project lanes, RPC edges, and selection', async () => {
    const { model, projection } = topologyFixture();
    const onSelect = vi.fn();
    const onNarrowFilters = vi.fn();
    const onBackToTree = vi.fn();
    const { rerender } = render(
      <ChainTopologyView
        model={model}
        projection={projection}
        selectedInstanceId="r0"
        onSelect={onSelect}
        onNarrowFilters={onNarrowFilters}
        onBackToTree={onBackToTree}
      />
    );

    expect(
      screen.getByRole('region', { name: '调用链拓扑' })
    ).toBeInTheDocument();
    expect(screen.getByTestId('react-flow-provider')).toBeInTheDocument();
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-node-count',
      '4'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-edge-count',
      '3'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-custom-node',
      'true'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-nodes-draggable',
      'false'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-nodes-connectable',
      'false'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-fit-view',
      'true'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-min-zoom',
      '0.2'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-max-zoom',
      '1.5'
    );
    expect(screen.getByTestId('react-flow-background')).toHaveAttribute(
      'data-gap',
      '24'
    );
    expect(screen.getByTestId('react-flow-background')).toHaveAttribute(
      'data-size',
      '1'
    );
    expect(screen.getByTestId('react-flow-controls')).toHaveAttribute(
      'data-show-interactive',
      'false'
    );
    expect(
      screen
        .getAllByTestId('project-lane')
        .map((lane) => lane.getAttribute('data-project'))
    ).toEqual(['gateway', 'payment']);
    expect(
      screen
        .getAllByRole('button')
        .map((button) => button.getAttribute('data-node-type'))
    ).toEqual([
      'chainTopology',
      'chainTopology',
      'chainTopology',
      'chainTopology',
    ]);
    expect(
      screen.getByRole('button', { name: 'OrderService#create' })
    ).toHaveAttribute('data-selected', 'true');
    expect(
      screen.getByRole('button', { name: 'OrderController#create' })
    ).toHaveAttribute('data-topology-kind', 'entry');
    expect(
      screen.getByRole('button', { name: 'OrderService#create' })
    ).toHaveAttribute('data-topology-kind', 'method');
    expect(
      screen.getByRole('button', { name: 'PaymentFacade#pay' })
    ).toHaveAttribute('data-topology-kind', 'rpc');
    expect(
      screen.getByRole('button', { name: 'PaymentMapper#insert' })
    ).toHaveAttribute('data-topology-kind', 'database');
    const rpcEdge = screen
      .getAllByTestId('flow-edge')
      .find((edge) => edge.getAttribute('data-target') === 'r0.b0.c0');
    expect(rpcEdge).toHaveAttribute('data-edge-class', 'rpc-edge');
    expect(rpcEdge).toHaveAttribute('data-has-marker', 'true');
    expect(
      screen.getAllByTestId('flow-edge').map((edge) => ({
        id: edge.getAttribute('data-edge-id'),
        source: edge.getAttribute('data-source'),
        target: edge.getAttribute('data-target'),
        className: edge.getAttribute('data-edge-class'),
      }))
    ).toEqual([
      {
        id: 'edge:entry->r0',
        source: 'entry',
        target: 'r0',
        className: 'selected-path-edge',
      },
      {
        id: 'edge:r0->r0.b0.c0',
        source: 'r0',
        target: 'r0.b0.c0',
        className: 'rpc-edge',
      },
      {
        id: 'edge:r0.b0.c0->r0.b0.c0.c0',
        source: 'r0.b0.c0',
        target: 'r0.b0.c0.c0',
        className: null,
      },
    ]);

    await userEvent.click(
      screen.getByRole('button', { name: 'PaymentFacade#pay' })
    );
    expect(onSelect).toHaveBeenCalledWith('r0.b0.c0');

    rerender(
      <ChainTopologyView
        model={model}
        projection={projection}
        selectedInstanceId="r0.b0.c0"
        onSelect={onSelect}
        onNarrowFilters={onNarrowFilters}
        onBackToTree={onBackToTree}
      />
    );
    expect(
      screen.getByRole('button', { name: 'PaymentFacade#pay' })
    ).toHaveAttribute('data-selected', 'true');
  });

  it('hard-caps a large topology and exposes only bounded recovery actions', async () => {
    const { model, projection } = largeFixture(700);
    const onNarrowFilters = vi.fn();
    const onBackToTree = vi.fn();
    render(
      <ChainTopologyView
        model={model}
        projection={projection}
        selectedInstanceId="entry"
        onSelect={vi.fn()}
        onNarrowFilters={onNarrowFilters}
        onBackToTree={onBackToTree}
      />
    );

    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-node-count',
      '300'
    );
    expect(screen.getByTestId('react-flow')).toHaveAttribute(
      'data-edge-count',
      '299'
    );
    expect(screen.getByText('已省略 401 个节点、401 条边')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '收窄过滤条件' }));
    await userEvent.click(screen.getByRole('button', { name: '回到树形视图' }));
    expect(onNarrowFilters).toHaveBeenCalledOnce();
    expect(onBackToTree).toHaveBeenCalledOnce();
  });

  it('passes only normalized available termination evidence to topology nodes', () => {
    const fixture = topologyFixture();
    const cycleModel = withTerminationEvidence(fixture.model, 'r0', 'cycle');
    const model = withTerminationEvidence(cycleModel, 'r0.b0.c0.c0', 'truncated');
    render(
      <ChainTopologyView
        model={model}
        projection={projectionFor(model)}
        selectedInstanceId={null}
        onSelect={vi.fn()}
        onNarrowFilters={vi.fn()}
        onBackToTree={vi.fn()}
      />
    );

    expect(
      screen.getByRole('button', { name: 'OrderService#create' })
    ).toHaveAttribute('data-termination', 'cycle');
    expect(
      screen.getByRole('button', { name: 'PaymentMapper#insert' })
    ).toHaveAttribute('data-termination', 'truncated');
    expect(
      screen.getByRole('button', { name: 'PaymentFacade#pay' })
    ).not.toHaveAttribute('data-termination');
  });
});
