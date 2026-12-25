// @vitest-environment jsdom
import { render, screen, waitFor } from '@testing-library/react';
import {
  ReactFlow,
  ReactFlowProvider,
  type Edge,
  type NodeTypes,
} from '@xyflow/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  ChainTopologyNode,
  type ChainTopologyNodeData,
  type ChainTopologyNodeType,
} from '@/components/chain/ChainTopologyNode';

const NODE_TYPES = { chainTopology: ChainTopologyNode } satisfies NodeTypes;

const TOPOLOGY_KIND_LABEL = {
  entry: 'API',
  method: 'DOMAIN',
  database: 'DATA',
  rpc: 'EXTERNAL',
} as const;

function rect(
  left: number,
  top: number,
  width: number,
  height: number
): DOMRect {
  return {
    x: left,
    y: top,
    left,
    top,
    right: left + width,
    bottom: top + height,
    width,
    height,
    toJSON: () => ({}),
  } as DOMRect;
}

class ImmediateResizeObserver implements ResizeObserver {
  constructor(private readonly callback: ResizeObserverCallback) {}

  observe(target: Element) {
    this.callback([{ target } as ResizeObserverEntry], this);
  }

  unobserve() {}

  disconnect() {}
}

function installReactFlowLayoutHarness() {
  vi.stubGlobal('ResizeObserver', ImmediateResizeObserver);
  vi.stubGlobal(
    'DOMMatrixReadOnly',
    class {
      m22 = 1;
    }
  );
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(
    function (this: HTMLElement) {
      if (this.classList.contains('react-flow__handle')) return 4;
      if (this.classList.contains('react-flow__node')) return 220;
      return 800;
    }
  );
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(
    function (this: HTMLElement) {
      if (this.classList.contains('react-flow__handle')) return 4;
      if (this.classList.contains('react-flow__node')) return 120;
      return 400;
    }
  );
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(
    function (this: HTMLElement) {
      const node = this.closest<HTMLElement>('.react-flow__node');
      const nodeLeft = node?.getAttribute('data-id') === 'target' ? 320 : 0;
      if (this.classList.contains('react-flow__handle-left')) {
        return rect(nodeLeft, 58, 4, 4);
      }
      if (this.classList.contains('react-flow__handle-right')) {
        return rect(nodeLeft + 216, 58, 4, 4);
      }
      if (this.classList.contains('react-flow__node')) {
        return rect(nodeLeft, 0, 220, 120);
      }
      return rect(0, 0, 800, 400);
    }
  );
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function renderConnectedNodes(
  sourceData: ChainTopologyNodeData,
  targetData: ChainTopologyNodeData
) {
  installReactFlowLayoutHarness();
  const nodes: ChainTopologyNodeType[] = [
    {
      id: 'source',
      type: 'chainTopology',
      position: { x: 0, y: 0 },
      width: 220,
      height: 120,
      data: sourceData,
    },
    {
      id: 'target',
      type: 'chainTopology',
      position: { x: 320, y: 0 },
      width: 220,
      height: 120,
      data: targetData,
    },
  ];
  const edges: Edge[] = [
    { id: 'edge:source->target', source: 'source', target: 'target' },
  ];
  const onError = vi.fn();

  const result = render(
    <div style={{ width: 800, height: 400 }}>
      <ReactFlowProvider>
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={NODE_TYPES}
          nodesDraggable={false}
          nodesConnectable={false}
          fitView={false}
          onError={onError}
        />
      </ReactFlowProvider>
    </div>
  );

  return { ...result, onError };
}

describe('ChainTopologyNode', () => {
  it('renders selected RPC semantics inside a real React Flow graph', async () => {
    const { onError } = renderConnectedNodes(
      {
        label: 'PaymentFacade#pay',
        subtitle: '支付',
        project: 'gateway',
        kind: 'rpc',
        selected: true,
        branchLabel: '已支付',
      },
      {
        label: 'PaymentMapper#insert',
        subtitle: 'insert payment',
        project: 'payment',
        kind: 'database',
        selected: false,
      }
    );

    expect(
      await screen.findByRole('button', { name: 'PaymentFacade#pay' })
    ).toHaveAttribute('aria-current', 'true');
    const rpcNode = screen.getByRole('button', { name: 'PaymentFacade#pay' });
    expect(rpcNode).toHaveAttribute('data-topology-kind', 'rpc');
    expect(rpcNode).toHaveAttribute('data-selected-path', 'true');
    expect(screen.getByText('当前路径')).toBeInTheDocument();
    expect(screen.getByText('gateway')).toBeInTheDocument();
    expect(screen.getByText(TOPOLOGY_KIND_LABEL.rpc)).toBeInTheDocument();
    expect(screen.getByText('已支付')).toBeInTheDocument();
    expect(rpcNode).not.toHaveClass('ring-2');
    expect(document.querySelector('.react-flow__handle-left')).not.toBeNull();
    expect(document.querySelector('.react-flow__handle-right')).not.toBeNull();

    await waitFor(() => {
      expect(document.querySelector('.react-flow__edge')).not.toBeNull();
      expect(onError.mock.calls.some(([code]) => String(code) === '008')).toBe(
        false
      );
    });
  });

  it('renders database semantics without selected state', async () => {
    renderConnectedNodes(
      {
        label: 'PaymentFacade#pay',
        subtitle: '支付',
        project: 'gateway',
        kind: 'rpc',
        selected: false,
      },
      {
        label: 'PaymentMapper#insert',
        subtitle: 'insert payment',
        project: 'payment',
        kind: 'database',
        selected: false,
      }
    );

    expect(
      await screen.findByRole('button', { name: 'PaymentMapper#insert' })
    ).not.toHaveAttribute('aria-current');
    const databaseNode = screen.getByRole('button', {
      name: 'PaymentMapper#insert',
    });
    expect(databaseNode).toHaveAttribute('data-topology-kind', 'database');
    expect(screen.getByText(TOPOLOGY_KIND_LABEL.database)).toBeInTheDocument();
    expect(screen.queryByText('当前路径')).not.toBeInTheDocument();
  });

  it('renders normalized termination evidence as a textual risk badge', async () => {
    renderConnectedNodes(
      {
        label: 'CycleService#run',
        subtitle: '',
        project: 'gateway',
        kind: 'method',
        selected: false,
        termination: 'cycle',
      },
      {
        label: 'CleanupService#run',
        subtitle: '',
        project: 'payment',
        kind: 'method',
        selected: false,
        termination: 'truncated',
      }
    );

    expect(
      await screen.findByRole('button', { name: 'CycleService#run' })
    ).toHaveAttribute('data-termination', 'cycle');
    expect(screen.getByText('循环')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'CleanupService#run' })
    ).toHaveAttribute('data-termination', 'truncated');
    expect(screen.getByText('截断')).toBeInTheDocument();
  });
});
