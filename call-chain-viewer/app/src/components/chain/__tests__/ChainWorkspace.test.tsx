// @vitest-environment jsdom

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createRef, useEffect, useRef, useState, type ReactNode } from 'react';
import { renderToString } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ChainWorkbenchShell,
  reduceChainEvidenceState,
  resolveChainShellLayout,
  type ChainEvidenceUiState,
} from '@/components/chain/ChainWorkbenchShell';
import { ChainCommandBar } from '@/components/chain/ChainCommandBar';
import { ChainWorkspace } from '@/components/chain/ChainWorkspace';
import {
  parseChainUrlState,
  updateChainSearchParams,
} from '@/lib/chain-url-state';
import type { CallChainDoc } from '@/types/dsl';

const favorites = vi.hoisted(() => ({
  toggleFavorite: vi.fn(),
  isFavorited: vi.fn<(id: string) => boolean>(() => false),
  isFavoritePending: vi.fn<(id: string) => boolean>(() => false),
}));
const virtualizerSpies = vi.hoisted(() => ({
  scrollToIndex: vi.fn(),
}));

Object.defineProperties(HTMLElement.prototype, {
  offsetHeight: { configurable: true, get: () => 720 },
  offsetWidth: { configurable: true, get: () => 800 },
});

vi.mock('@/hooks/useFavorites', () => ({
  useFavorites: () => ({
    favorites: [],
    loaded: true,
    addFavorite: vi.fn(),
    removeFavorite: vi.fn(),
    ...favorites,
  }),
}));

vi.mock('@xyflow/react', () => ({
  ReactFlow: ({
    nodes,
    children,
    onNodeClick,
  }: {
    nodes: Array<{ id: string; data: { label: string } }>;
    children?: ReactNode;
    onNodeClick: (_event: unknown, node: { id: string }) => void;
  }) => (
    <div data-testid="react-flow">
      {children}
      {nodes.map((node) => (
        <button
          key={node.id}
          type="button"
          data-node-id={node.id}
          onClick={() => onNodeClick({}, node)}
        >
          {node.data.label}
        </button>
      ))}
    </div>
  ),
  ReactFlowProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
  ViewportPortal: ({ children }: { children: ReactNode }) => <>{children}</>,
  Background: () => null,
  Controls: () => null,
}));

vi.mock('@tanstack/react-virtual', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-virtual')>();
  return {
    ...actual,
    useVirtualizer: (
      options: Parameters<typeof actual.useVirtualizer>[0]
    ) => {
      const instance = actual.useVirtualizer(options);
      return new Proxy(instance, {
        get(target, property, receiver) {
          if (property !== 'scrollToIndex') {
            return Reflect.get(target, property, receiver);
          }
          return (...args: Parameters<typeof target.scrollToIndex>) => {
            virtualizerSpies.scrollToIndex(...args);
            return target.scrollToIndex(...args);
          };
        },
      });
    },
  };
});

const document: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:post',
    path: '/orders',
    handler: 'OrderController#create',
    file: 'OrderController.java:1-10',
    methodHash: 'entry-hash',
  },
  chain: [
    {
      call: 'PaymentFacade#pay',
      type: 'rpc:dubbo[payment]' as never,
      file: 'PaymentFacade.java:1-10',
      methodHash: 'rpc-hash',
      desc: '支付调用',
      children: [
        {
          call: 'PaymentMapper#insert',
          type: 'db:insert t_payment' as never,
          file: 'PaymentMapper.java:1-10',
          methodHash: 'db-hash',
          desc: '写支付记录',
        },
      ],
    },
  ],
};

const deepDocument: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:get',
    path: '/deep',
    handler: 'DeepController#run',
    file: 'DeepController.java:1-10',
    methodHash: 'deep-entry-hash',
  },
  chain: [
    {
      call: 'LevelOneService#run',
      type: 'internal',
      file: 'LevelOneService.java:1-10',
      methodHash: 'level-one-hash',
      desc: '第一层调用',
      children: [
        {
          call: 'LevelTwoService#run',
          type: 'internal',
          file: 'LevelTwoService.java:1-10',
          methodHash: 'level-two-hash',
          desc: '第二层调用',
          children: [
            {
              call: 'LevelThreeService#run',
              type: 'internal',
              file: 'LevelThreeService.java:1-10',
              methodHash: 'level-three-hash',
              desc: '第三层调用',
              children: [
                {
                  call: 'DeepMapper#insert',
                  type: 'db:insert t_deep' as never,
                  file: 'DeepMapper.java:1-10',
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

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  });
  act(() => window.dispatchEvent(new Event('resize')));
}

function renderWorkspace(
  overrides: Partial<React.ComponentProps<typeof ChainWorkspace>> = {}
) {
  const callbacks = {
    onUrlPatch: vi.fn(),
    onDefaultViewChange: vi.fn(),
    onDefaultEvidenceChange: vi.fn(),
    onKeyNodeTagsChange: vi.fn(),
  };
  return {
    ...callbacks,
    ...render(
      <ChainWorkspace
        chainId="entry-hash"
        document={document}
        project="gateway"
        uri="/orders"
        urlState={{
          view: 'tree',
          query: '',
          node: undefined,
          nodeHash: undefined,
          panel: undefined,
        }}
        defaultView="tree"
        defaultEvidence={undefined}
        initialKeyNodeTags={new Set(['rpc:dubbo', 'db:insert'])}
        currentHref="/chain/entry-hash?project=gateway"
        {...callbacks}
        {...overrides}
      />
    ),
  };
}

function ControlledWorkspace({
  initial = 'view=tree',
  chainDocument = document,
}: {
  initial?: string;
  chainDocument?: CallChainDoc;
}) {
  const [params, setParams] = useState(() => new URLSearchParams(initial));
  const urlState = parseChainUrlState(params);

  return (
    <>
      <output data-testid="chain-url">{params.toString()}</output>
      <ChainWorkspace
        chainId={chainDocument.entry.methodHash ?? 'entry-hash'}
        document={chainDocument}
        project="gateway"
        uri="/orders"
        urlState={urlState}
        defaultView="tree"
        defaultEvidence={undefined}
        initialKeyNodeTags={new Set(['rpc:dubbo', 'db:insert'])}
        currentHref={`/chain/entry-hash?${params.toString()}`}
        onUrlPatch={(patch) =>
          setParams((current) => updateChainSearchParams(current, patch))
        }
        onDefaultViewChange={vi.fn()}
        onDefaultEvidenceChange={vi.fn()}
        onKeyNodeTagsChange={vi.fn()}
      />
    </>
  );
}

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: 1440,
  });
  act(() => window.dispatchEvent(new Event('resize')));
  favorites.toggleFavorite.mockReset();
  favorites.isFavorited.mockReset();
  favorites.isFavoritePending.mockReset();
  virtualizerSpies.scrollToIndex.mockReset();
  favorites.isFavorited.mockReturnValue(false);
  favorites.isFavoritePending.mockReturnValue(false);
});

afterEach(() => vi.unstubAllGlobals());

describe('ChainCommandBar', () => {
  function renderCommandBar() {
    const callbacks = {
      onViewChange: vi.fn(),
      onOpenEvidence: vi.fn(),
      onToggleFavorite: vi.fn(),
      onGenerateSummary: vi.fn(),
      onViewYaml: vi.fn(),
      onCopyLink: vi.fn(),
      onCopyYaml: vi.fn(),
      onDownloadYaml: vi.fn(),
    };
    const evidenceButtonRef = createRef<HTMLButtonElement>();
    const moreButtonRef = createRef<HTMLButtonElement>();
    return {
      callbacks,
      evidenceButtonRef,
      moreButtonRef,
      ...render(
        <ChainCommandBar
          title="OrderController#create"
          description="创建订单"
          project="gateway"
          uri="/orders"
          entryType="http:post"
          methodHash="entry-hash"
          view="tree"
          evidencePinned={false}
          evidenceButtonRef={evidenceButtonRef}
          moreButtonRef={moreButtonRef}
          favoritePressed={false}
          favoritePending={false}
          favoriteReady
          summaryPending={false}
          filters={<button type="button">筛选占位</button>}
          {...callbacks}
        />
      ),
    };
  }

  it('exposes chain identity, route metadata, primary commands, and no English eyebrow', async () => {
    const user = userEvent.setup();
    const { callbacks } = renderCommandBar();

    expect(screen.getByRole('heading', { name: 'OrderController#create' })).toBeInTheDocument();
    expect(screen.getByText('创建订单')).toBeInTheDocument();
    for (const technicalText of [
      'gateway',
      '/orders',
      'http:post',
      'entry-hash',
    ]) {
      expect(screen.getByText(technicalText)).toHaveAttribute('data-technical');
    }
    expect(screen.queryByText('Trace IDE · Chain Workspace')).not.toBeInTheDocument();

    expect(screen.getByRole('button', { name: '树形视图' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    expect(screen.getByRole('button', { name: '拓扑视图' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '证据' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '收藏链路' })).toBeInTheDocument();
    const summary = screen.getByRole('button', { name: '生成摘要' });
    expect(summary).toHaveAttribute('data-accent', 'solid');
    expect(screen.getByRole('button', { name: '更多操作' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '筛选占位' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    await user.click(screen.getByRole('button', { name: '证据' }));
    await user.click(screen.getByRole('button', { name: '收藏链路' }));
    await user.click(summary);
    expect(callbacks.onViewChange).toHaveBeenCalledWith('topology');
    expect(callbacks.onOpenEvidence).toHaveBeenCalledTimes(1);
    expect(callbacks.onToggleFavorite).toHaveBeenCalledTimes(1);
    expect(callbacks.onGenerateSummary).toHaveBeenCalledTimes(1);

    for (const hiddenAction of [
      '复制链接',
      '查看 YAML',
      '复制 YAML',
      '下载 YAML',
    ]) {
      expect(
        screen.queryByRole('menuitem', { name: hiddenAction })
      ).not.toBeInTheDocument();
    }
  });

  it('focuses the first More action and restores More focus after Escape and outside click', async () => {
    const user = userEvent.setup();
    renderCommandBar();
    const more = screen.getByRole('button', { name: '更多操作' });

    await user.click(more);
    const menu = screen.getByRole('menu', { name: '更多操作' });
    expect(menu).toBeInTheDocument();
    expect(menu.parentElement).toBe(window.document.body);
    expect(screen.getByRole('menuitem', { name: '复制链接' })).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(more).toHaveFocus();

    await user.click(more);
    fireEvent.mouseDown(window.document.body);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(more).toHaveFocus();
  });

  it('navigates More actions with arrow and boundary keys', async () => {
    const user = userEvent.setup();
    renderCommandBar();

    await user.click(screen.getByRole('button', { name: '更多操作' }));
    const items = screen.getAllByRole('menuitem');
    expect(items[0]).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();
    await user.keyboard('{End}');
    expect(items.at(-1)).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(items[0]).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(items.at(-1)).toHaveFocus();
    await user.keyboard('{Home}');
    expect(items[0]).toHaveFocus();
  });

  it('closes More and retains the invoked command-bar action focus', async () => {
    const user = userEvent.setup();
    const { callbacks } = renderCommandBar();
    const more = screen.getByRole('button', { name: '更多操作' });
    const evidence = screen.getByRole('button', { name: '证据' });

    await user.click(more);
    await user.click(evidence);

    expect(callbacks.onOpenEvidence).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(evidence).toHaveFocus();
  });

  it('restores More focus after copy and download actions but leaves YAML view focus to its drawer', async () => {
    const user = userEvent.setup();
    const { callbacks } = renderCommandBar();
    const more = screen.getByRole('button', { name: '更多操作' });

    for (const [name, callback] of [
      ['复制链接', callbacks.onCopyLink],
      ['复制 YAML', callbacks.onCopyYaml],
      ['下载 YAML', callbacks.onDownloadYaml],
    ] as const) {
      await user.click(more);
      await user.click(screen.getByRole('menuitem', { name }));
      expect(callback).toHaveBeenCalledTimes(1);
      expect(more).toHaveFocus();
    }

    await user.click(more);
    await user.click(screen.getByRole('menuitem', { name: '查看 YAML' }));
    expect(callbacks.onViewYaml).toHaveBeenCalledTimes(1);
    expect(more).not.toHaveFocus();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });
});

describe('ChainWorkspace', () => {
  it('starts in A without permanent evidence and opens the selected node in a dialog', async () => {
    const user = userEvent.setup();
    render(<ControlledWorkspace />);

    expect(screen.getByRole('tree', { name: '调用链树' })).toBeInTheDocument();
    expect(screen.queryByRole('complementary')).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: '调用链证据' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '证据' }));

    expect(screen.getByRole('dialog', { name: '调用链证据' })).toHaveTextContent(
      'OrderController#create'
    );
    await user.keyboard('{Escape}');
    expect(screen.getByRole('button', { name: '证据' })).toHaveFocus();
  });

  it('pins, suspends, restores, and unpins evidence through controlled URL intent', async () => {
    setViewport(1440);
    const user = userEvent.setup();
    const view = render(<ControlledWorkspace />);

    await user.click(screen.getByRole('button', { name: '证据' }));
    await user.click(screen.getByRole('button', { name: '固定证据' }));
    const shell = view.container.querySelector('[data-chain-workbench]');
    expect(screen.getByTestId('chain-url')).toHaveTextContent('evidence=pinned');
    expect(shell).toHaveAttribute('data-evidence-presentation', 'pinned');
    expect(shell).toHaveAttribute('data-evidence-width', '360');
    expect(
      screen.getByRole('complementary', { name: '调用链证据' })
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    expect(screen.getByTestId('chain-url')).toHaveTextContent('evidence=pinned');
    expect(
      screen.queryByRole('complementary', { name: '调用链证据' })
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: '调用链证据' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '树形视图' }));
    expect(
      screen.getByRole('complementary', { name: '调用链证据' })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消固定证据' }));
    expect(screen.getByTestId('chain-url')).not.toHaveTextContent('evidence=');
    expect(screen.queryByRole('complementary', { name: '调用链证据' })).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: '调用链证据' })).not.toBeInTheDocument();
  });

  it('retains selection, filters, expansion, and both surface identities across view changes', async () => {
    const user = userEvent.setup();
    render(<ControlledWorkspace />);
    const treeSurface = screen.getByTestId('chain-tree-surface');

    await user.click(
      screen.getByRole('treeitem', { name: /PaymentMapper#insert/ })
    );
    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    await user.type(screen.getByRole('searchbox', { name: '链内搜索' }), 'Payment');
    await user.click(screen.getByRole('checkbox', { name: '包含 db:insert' }));
    await user.click(screen.getByRole('button', { name: '折叠 PaymentFacade#pay' }));
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    const topologySurface = screen.getByTestId('chain-topology-surface');
    expect(treeSurface).toHaveAttribute('hidden');
    expect(treeSurface).toHaveAttribute('inert');
    expect(screen.getByTestId('chain-url')).toHaveTextContent('node=r0.c0');
    expect(screen.getByTestId('chain-url')).toHaveTextContent('q=Payment');

    await user.click(screen.getByRole('button', { name: '树形视图' }));
    expect(screen.getByTestId('chain-tree-surface')).toBe(treeSurface);
    expect(screen.getByTestId('chain-topology-surface')).toBe(topologySurface);
    expect(topologySurface).toHaveAttribute('hidden');
    expect(topologySurface).toHaveAttribute('inert');
    expect(
      screen.getByRole('button', { name: '移除包含 db:insert' })
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '移除搜索 Payment' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '移除搜索 Payment' }));
    await user.click(screen.getByRole('button', { name: '移除包含 db:insert' }));
    expect(
      screen.getByRole('button', { name: '展开 PaymentFacade#pay' })
    ).toBeInTheDocument();
  });

  it('keeps one evidence inspector synchronized from tree, minimap, and topology selection', async () => {
    const user = userEvent.setup();
    const { container } = render(<ControlledWorkspace />);

    await user.click(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    expect(screen.getByRole('dialog', { name: '调用链证据' })).toHaveTextContent(
      'PaymentFacade#pay'
    );
    await user.keyboard('{Escape}');

    await user.click(
      screen.getByRole('button', { name: '定位数据库 PaymentMapper#insert' })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    expect(screen.getByRole('dialog', { name: '调用链证据' })).toHaveTextContent(
      'PaymentMapper#insert'
    );
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    await user.click(screen.getByRole('button', { name: 'PaymentFacade#pay' }));
    await user.click(screen.getByRole('button', { name: '证据' }));
    expect(screen.getByRole('dialog', { name: '调用链证据' })).toHaveTextContent(
      'PaymentFacade#pay'
    );
    expect(container.querySelectorAll('[aria-label="证据检查器"]')).toHaveLength(1);
  });

  it('shows distinct no-match and empty-downstream states and clears only active filters', async () => {
    const user = userEvent.setup();
    const { unmount } = render(<ControlledWorkspace />);

    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    await user.type(screen.getByRole('searchbox', { name: '链内搜索' }), 'missing');
    await user.keyboard('{Escape}');
    expect(screen.getByText('没有符合当前条件的调用节点')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '清除全部筛选' }));
    expect(screen.queryByText('没有符合当前条件的调用节点')).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '移除关键节点 rpc:dubbo' })
    ).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    expect(
      screen.getByRole('checkbox', { name: '关键节点 rpc:dubbo' })
    ).toBeChecked();
    unmount();

    renderWorkspace({ document: { ...document, chain: [] } });
    expect(screen.getByText('当前入口没有可展示的下游调用')).toBeInTheDocument();
  });

  it('does not report no matches when a collapsed ancestor retains a deep tag match', async () => {
    const user = userEvent.setup();
    render(<ControlledWorkspace />);

    await user.click(
      screen.getByRole('button', { name: '折叠 OrderController#create' })
    );
    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    await user.click(screen.getByRole('checkbox', { name: '包含 db:insert' }));
    await user.keyboard('{Escape}');

    expect(
      screen.queryByText('没有符合当前条件的调用节点')
    ).not.toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: '移除包含 db:insert' })
    );
    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    await user.click(screen.getByRole('checkbox', { name: '包含 mq:send' }));
    await user.keyboard('{Escape}');

    expect(screen.getByText('没有符合当前条件的调用节点')).toBeInTheDocument();
  });

  it('locates a deep URL occurrence once after its ancestors become visible', async () => {
    render(
      <ControlledWorkspace
        initial="view=tree&node=r0.c0.c0.c0&nodeHash=deep-target-hash"
        chainDocument={deepDocument}
      />
    );

    const target = await screen.findByRole('treeitem', {
      name: /DeepMapper#insert/,
    });
    expect(target).toHaveAttribute('aria-selected', 'true');
    expect(
      screen.getByRole('treeitem', { name: /LevelThreeService#run/ })
    ).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() =>
      expect(virtualizerSpies.scrollToIndex).toHaveBeenCalledTimes(1)
    );
    expect(virtualizerSpies.scrollToIndex).toHaveBeenCalledWith(4, {
      align: 'center',
    });
    expect(virtualizerSpies.scrollToIndex).not.toHaveBeenCalledWith(
      0,
      expect.anything()
    );
  });

  it('does not scroll for a pure view round trip and locates one topology selection on return', async () => {
    const user = userEvent.setup();
    render(<ControlledWorkspace />);
    const tree = screen.getByRole('tree', { name: '调用链树' });
    const scrollTo = vi.fn();
    Object.defineProperty(tree, 'scrollTo', { configurable: true, value: scrollTo });
    tree.scrollTop = 137;

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    await user.click(screen.getByRole('button', { name: '树形视图' }));
    expect(scrollTo).not.toHaveBeenCalled();
    expect(tree.scrollTop).toBe(137);

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    await user.click(screen.getByRole('button', { name: 'PaymentMapper#insert' }));
    await user.click(screen.getByRole('button', { name: '树形视图' }));
    await waitFor(() => expect(scrollTo).toHaveBeenCalledTimes(1));
  });

  it('focuses inline summary in B and does not turn it into a dialog after switching to C', async () => {
    setViewport(1440);
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ summary: '摘要内容' }),
    }));
    const user = userEvent.setup();
    render(<ControlledWorkspace initial="view=tree&evidence=pinned" />);

    await user.click(screen.getByRole('button', { name: '生成摘要' }));
    const summaryTab = screen.getByRole('tab', { name: '摘要' });
    await waitFor(() => expect(summaryTab).toHaveFocus());
    expect(summaryTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('dialog', { name: '调用链证据' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    expect(screen.getByTestId('chain-url')).toHaveTextContent('evidence=pinned');
    expect(screen.queryByRole('dialog', { name: '调用链证据' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '证据' }));
    expect(screen.getByRole('dialog', { name: '调用链证据' })).toBeInTheDocument();
  });

  it('resolves the chain-only evidence presentation from view, intent, and viewport', () => {
    expect(resolveChainShellLayout('tree', 'pinned', 1440)).toEqual({
      evidencePresentation: 'pinned',
      pinnedWidth: 360,
    });
    expect(resolveChainShellLayout('tree', 'pinned', 1280)).toEqual({
      evidencePresentation: 'pinned',
      pinnedWidth: 320,
    });
    expect(resolveChainShellLayout('tree', 'pinned', 1180)).toEqual({
      evidencePresentation: 'overlay',
      pinnedWidth: null,
    });
    expect(resolveChainShellLayout('tree', undefined, 1024)).toEqual({
      evidencePresentation: 'overlay',
      pinnedWidth: null,
    });
    expect(resolveChainShellLayout('tree', undefined, 820)).toEqual({
      evidencePresentation: 'drawer',
      pinnedWidth: null,
    });
    expect(resolveChainShellLayout('topology', 'pinned', 1440)).toEqual({
      evidencePresentation: 'overlay',
      pinnedWidth: null,
    });
  });

  it('uses deterministic 1440 layout markup before the mount effect syncs the browser viewport', () => {
    setViewport(820);
    const evidenceTriggerRef = createRef<HTMLButtonElement>();
    const evidenceRegionRef = createRef<HTMLDivElement>();
    const markup = renderToString(
      <ChainWorkbenchShell
        header={<button ref={evidenceTriggerRef}>打开证据</button>}
        evidence={<button type="button">证据操作</button>}
        view="tree"
        evidenceMode="pinned"
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={vi.fn()}
      >
        主工作区
      </ChainWorkbenchShell>
    );

    expect(markup).toContain('data-evidence-presentation="pinned"');
    expect(markup).toContain('data-evidence-width="360"');
    expect(markup).toContain('role="complementary"');
    expect(markup).not.toContain('aria-modal="true"');
  });

  it('reduces evidence intent without depending on responsive presentation', () => {
    expect(
      reduceChainEvidenceState(
        'tree',
        { mode: 'pinned', open: true },
        'open'
      )
    ).toEqual({ mode: 'pinned', open: false });
    expect(
      reduceChainEvidenceState(
        'tree',
        { mode: undefined, open: false },
        'open'
      )
    ).toEqual({ mode: undefined, open: true });
    expect(
      reduceChainEvidenceState(
        'topology',
        { mode: 'pinned', open: false },
        'open'
      )
    ).toEqual({ mode: 'pinned', open: true });
    expect(
      reduceChainEvidenceState(
        'tree',
        { mode: undefined, open: true },
        'pin'
      )
    ).toEqual({ mode: 'pinned', open: false });
    expect(
      reduceChainEvidenceState(
        'tree',
        { mode: 'pinned', open: false },
        'unpin'
      )
    ).toEqual({ mode: undefined, open: false });
    expect(
      reduceChainEvidenceState(
        'tree',
        { mode: 'pinned', open: false },
        'close'
      )
    ).toEqual({ mode: undefined, open: false });
    expect(
      reduceChainEvidenceState(
        'topology',
        { mode: 'pinned', open: true },
        'close'
      )
    ).toEqual({ mode: 'pinned', open: false });
    expect(
      reduceChainEvidenceState(
        'topology',
        { mode: undefined, open: true },
        'close'
      )
    ).toEqual({ mode: undefined, open: false });
  });

  it('keeps one evidence region mounted across closed, pinned, overlay, drawer, and suspended states', async () => {
    setViewport(1024);
    const evidenceTriggerRef = createRef<HTMLButtonElement>();
    const evidenceRegionRef = createRef<HTMLDivElement>();
    const onEvidenceStateChange = vi.fn();
    let mountCount = 0;

    function MountProbe() {
      useEffect(() => {
        mountCount += 1;
      }, []);
      return <button type="button">末尾证据操作</button>;
    }

    const evidence = <MountProbe />;
    const header = <button ref={evidenceTriggerRef}>打开证据</button>;
    const view = render(
      <ChainWorkbenchShell
        header={header}
        evidence={evidence}
        view="tree"
        evidenceMode={undefined}
        evidenceOpen
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={onEvidenceStateChange}
      >
        主工作区
      </ChainWorkbenchShell>
    );

    const shell = view.container.querySelector('[data-chain-workbench]');
    const evidenceRegion = evidenceRegionRef.current;
    expect(shell).toHaveAttribute('data-view', 'tree');
    expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');
    expect(
      screen.getByRole('dialog', { name: '调用链证据' })
    ).toHaveAttribute('aria-modal', 'true');
    expect(
      view.container.querySelector('[data-chain-evidence-backdrop]')
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '关闭证据' })).toHaveFocus()
    );
    expect(mountCount).toBe(1);

    setViewport(820);
    expect(shell).toHaveAttribute('data-evidence-presentation', 'drawer');
    expect(evidenceRegionRef.current).toBe(evidenceRegion);
    expect(mountCount).toBe(1);
    expect(onEvidenceStateChange).not.toHaveBeenCalled();

    view.rerender(
      <ChainWorkbenchShell
        header={header}
        evidence={evidence}
        view="tree"
        evidenceMode={undefined}
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={onEvidenceStateChange}
      >
        主工作区
      </ChainWorkbenchShell>
    );
    expect(evidenceRegionRef.current).toBe(evidenceRegion);
    expect(evidenceRegion).toHaveAttribute('hidden');
    expect(evidenceRegion).toHaveAttribute('inert');
    expect(mountCount).toBe(1);

    setViewport(1440);
    view.rerender(
      <ChainWorkbenchShell
        header={header}
        evidence={evidence}
        view="tree"
        evidenceMode="pinned"
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={onEvidenceStateChange}
      >
        主工作区
      </ChainWorkbenchShell>
    );
    expect(shell).toHaveAttribute('data-evidence-presentation', 'pinned');
    expect(shell).toHaveAttribute('data-evidence-width', '360');
    expect(
      screen.getByRole('complementary', { name: '调用链证据' })
    ).not.toHaveAttribute('aria-modal');
    expect(
      screen.queryByRole('button', { name: '关闭证据' })
    ).not.toBeInTheDocument();
    expect(evidenceRegionRef.current).toBe(evidenceRegion);
    expect(mountCount).toBe(1);

    setViewport(1180);
    expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');
    expect(
      screen.getByRole('dialog', { name: '调用链证据' })
    ).toBeInTheDocument();
    expect(evidenceRegionRef.current).toBe(evidenceRegion);
    expect(onEvidenceStateChange).not.toHaveBeenCalled();

    view.rerender(
      <ChainWorkbenchShell
        header={header}
        evidence={evidence}
        view="topology"
        evidenceMode="pinned"
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={onEvidenceStateChange}
      >
        主工作区
      </ChainWorkbenchShell>
    );
    expect(shell).toHaveAttribute('data-view', 'topology');
    expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');
    expect(evidenceRegionRef.current).toBe(evidenceRegion);
    expect(evidenceRegion).toHaveAttribute('hidden');
    expect(evidenceRegion).toHaveAttribute('inert');
    expect(mountCount).toBe(1);
  });

  it.each([1180, 820])(
    'focuses the first dialog action when wide pinned evidence becomes modal at %i px',
    async (width) => {
      setViewport(1440);
      const evidenceTriggerRef = createRef<HTMLButtonElement>();
      const evidenceRegionRef = createRef<HTMLDivElement>();
      render(
        <ChainWorkbenchShell
          header={<button ref={evidenceTriggerRef}>打开证据</button>}
          evidence={<button type="button">证据操作</button>}
          view="tree"
          evidenceMode="pinned"
          evidenceOpen={false}
          evidenceTriggerRef={evidenceTriggerRef}
          evidenceRegionRef={evidenceRegionRef}
          onEvidenceStateChange={vi.fn()}
        >
          主工作区
        </ChainWorkbenchShell>
      );

      expect(
        screen.queryByRole('button', { name: '关闭证据' })
      ).not.toBeInTheDocument();
      evidenceTriggerRef.current?.focus();
      setViewport(width);

      await waitFor(() =>
        expect(screen.getByRole('button', { name: '关闭证据' })).toHaveFocus()
      );
    }
  );

  it('does not move focus to the evidence trigger when topology suspends a pinned panel', async () => {
    setViewport(1440);
    const evidenceTriggerRef = createRef<HTMLButtonElement>();
    const topologySwitchRef = createRef<HTMLButtonElement>();
    const evidenceRegionRef = createRef<HTMLDivElement>();
    const header = (
      <>
        <button ref={evidenceTriggerRef}>打开证据</button>
        <button ref={topologySwitchRef}>拓扑视图</button>
      </>
    );
    const view = render(
      <ChainWorkbenchShell
        header={header}
        evidence={<button type="button">证据操作</button>}
        view="tree"
        evidenceMode="pinned"
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={vi.fn()}
      >
        主工作区
      </ChainWorkbenchShell>
    );

    topologySwitchRef.current?.focus();
    expect(topologySwitchRef.current).toHaveFocus();
    view.rerender(
      <ChainWorkbenchShell
        header={header}
        evidence={<button type="button">证据操作</button>}
        view="topology"
        evidenceMode="pinned"
        evidenceOpen={false}
        evidenceTriggerRef={evidenceTriggerRef}
        evidenceRegionRef={evidenceRegionRef}
        onEvidenceStateChange={vi.fn()}
      >
        主工作区
      </ChainWorkbenchShell>
    );
    await act(async () => {
      await Promise.resolve();
    });

    expect(topologySwitchRef.current).toHaveFocus();
    expect(evidenceTriggerRef.current).not.toHaveFocus();
  });

  it.each([1440, 1180])(
    'restores the evidence trigger after unpin hides the panel at %i px',
    async (width) => {
      setViewport(width);
      const user = userEvent.setup();
      const onEvidenceStateChange = vi.fn();

      function ControlledPinnedShell() {
        const [evidenceState, setEvidenceState] =
          useState<ChainEvidenceUiState>({ mode: 'pinned', open: false });
        const evidenceTriggerRef = useRef<HTMLButtonElement>(null);
        const evidenceRegionRef = useRef<HTMLDivElement>(null);
        const applyState = (next: ChainEvidenceUiState) => {
          onEvidenceStateChange(next);
          setEvidenceState(next);
        };
        return (
          <ChainWorkbenchShell
            header={<button ref={evidenceTriggerRef}>打开证据</button>}
            evidence={<button type="button">证据操作</button>}
            view="tree"
            evidenceMode={evidenceState.mode}
            evidenceOpen={evidenceState.open}
            evidenceTriggerRef={evidenceTriggerRef}
            evidenceRegionRef={evidenceRegionRef}
            onEvidenceStateChange={applyState}
          >
            主工作区
          </ChainWorkbenchShell>
        );
      }

      render(<ControlledPinnedShell />);
      await user.click(
        await screen.findByRole('button', { name: '取消固定证据' })
      );

      expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
        mode: undefined,
        open: false,
      });
      await waitFor(() =>
        expect(screen.getByRole('button', { name: '打开证据' })).toHaveFocus()
      );
    }
  );

  it('traps modal focus, restores the trigger, and routes pin and close actions through the reducer', async () => {
    setViewport(1024);
    const user = userEvent.setup();
    const onEvidenceStateChange = vi.fn();

    function ControlledShell() {
      const [evidenceState, setEvidenceState] = useState<ChainEvidenceUiState>({
        mode: undefined,
        open: true,
      });
      const evidenceTriggerRef = useRef<HTMLButtonElement>(null);
      const evidenceRegionRef = useRef<HTMLDivElement>(null);
      const applyState = (next: ChainEvidenceUiState) => {
        onEvidenceStateChange(next);
        setEvidenceState(next);
      };
      return (
        <ChainWorkbenchShell
          header={
            <button
              ref={evidenceTriggerRef}
              type="button"
              onClick={() =>
                applyState(
                  reduceChainEvidenceState('tree', evidenceState, 'open')
                )
              }
            >
              打开证据
            </button>
          }
          evidence={
            <>
              <button type="button">证据操作</button>
              <button type="button">末尾证据操作</button>
            </>
          }
          view="tree"
          evidenceMode={evidenceState.mode}
          evidenceOpen={evidenceState.open}
          evidenceTriggerRef={evidenceTriggerRef}
          evidenceRegionRef={evidenceRegionRef}
          onEvidenceStateChange={applyState}
        >
          主工作区
        </ChainWorkbenchShell>
      );
    }

    const { container } = render(<ControlledShell />);
    const closeButton = screen.getByRole('button', { name: '关闭证据' });
    const lastAction = screen.getByRole('button', { name: '末尾证据操作' });
    await waitFor(() => expect(closeButton).toHaveFocus());

    lastAction.focus();
    await user.tab();
    expect(closeButton).toHaveFocus();
    await user.tab({ shift: true });
    expect(lastAction).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
      mode: undefined,
      open: false,
    });
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '打开证据' })).toHaveFocus()
    );

    await user.click(screen.getByRole('button', { name: '打开证据' }));
    await user.click(screen.getByRole('button', { name: '固定证据' }));
    expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
      mode: 'pinned',
      open: false,
    });
    expect(
      screen.getByRole('button', { name: '取消固定证据' })
    ).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
      mode: undefined,
      open: false,
    });
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '打开证据' })).toHaveFocus()
    );

    await user.click(screen.getByRole('button', { name: '打开证据' }));
    fireEvent.mouseDown(
      container.querySelector('[data-chain-evidence-backdrop]') as HTMLElement
    );
    expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
      mode: undefined,
      open: false,
    });

    await user.click(screen.getByRole('button', { name: '打开证据' }));
    await user.click(screen.getByRole('button', { name: '固定证据' }));
    await user.click(screen.getByRole('button', { name: '取消固定证据' }));
    expect(onEvidenceStateChange).toHaveBeenLastCalledWith({
      mode: undefined,
      open: false,
    });
  });

  it('shares selection and URL actions across the workbench shell, YAML drawer, and view switch', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const { onUrlPatch, onDefaultViewChange } = renderWorkspace();

    expect(
      screen.getByRole('main', { name: '调用链主工作区' })
    ).toBeInTheDocument();
    await user.click(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    expect(
      screen.getByRole('dialog', { name: '调用链证据' })
    ).toHaveTextContent('PaymentFacade#pay');
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: '拓扑视图' }));
    expect(onUrlPatch).toHaveBeenCalledWith({ view: 'topology' });
    expect(onDefaultViewChange).toHaveBeenCalledWith('topology');
    const moreActions = screen.getByRole('button', { name: '更多操作' });
    await user.click(moreActions);
    await user.click(screen.getByRole('menuitem', { name: '查看 YAML' }));
    expect(onUrlPatch).toHaveBeenCalledWith({ panel: 'yaml' });
    await user.click(screen.getByRole('button', { name: '关闭 YAML' }));
    expect(onUrlPatch).toHaveBeenCalledWith({ panel: null });
    await waitFor(() => expect(moreActions).toHaveFocus());
    await user.click(moreActions);
    await user.click(screen.getByRole('menuitem', { name: '复制链接' }));
    expect(writeText).toHaveBeenCalledWith('/chain/entry-hash?project=gateway');
  });

  it('maps chain favorites to the decoded chain identity and current route URL', async () => {
    const user = userEvent.setup();
    renderWorkspace();

    await user.click(screen.getByRole('button', { name: '收藏链路' }));
    expect(favorites.toggleFavorite).toHaveBeenCalledWith({
      id: 'favorite:chain:gateway:entry-hash',
      type: 'chain',
      title: 'OrderController#create',
      subtitle: '/orders',
      href: '/chain/entry-hash?project=gateway',
    });
  });

  it('reports a favorite mutation failure without presenting it as a copy success', async () => {
    const user = userEvent.setup();
    favorites.toggleFavorite.mockRejectedValueOnce(new Error('收藏服务不可用'));
    renderWorkspace();

    await user.click(screen.getByRole('button', { name: '收藏链路' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      '收藏服务不可用'
    );
    expect(screen.queryByText('已复制')).not.toBeInTheDocument();
  });

  it('reports a link copy failure and clears it after a successful retry', async () => {
    const user = userEvent.setup();
    const writeText = vi
      .fn()
      .mockRejectedValueOnce(new Error('clipboard denied'))
      .mockResolvedValueOnce(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const execCommand = vi.fn(() => false);
    Object.defineProperty(window.document, 'execCommand', {
      configurable: true,
      value: execCommand,
    });
    renderWorkspace();

    await user.click(screen.getByRole('button', { name: '更多操作' }));
    await user.click(screen.getByRole('menuitem', { name: '复制链接' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('复制失败');
    expect(execCommand).toHaveBeenCalledWith('copy');
    expect(screen.queryByText('已复制')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多操作' }));
    await user.click(screen.getByRole('menuitem', { name: '复制链接' }));

    expect(await screen.findByRole('status')).toHaveTextContent('已复制');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('reports a YAML copy failure and can retry successfully', async () => {
    const user = userEvent.setup();
    const writeText = vi
      .fn()
      .mockRejectedValueOnce(new Error('clipboard denied'))
      .mockResolvedValueOnce(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const execCommand = vi.fn(() => false);
    Object.defineProperty(window.document, 'execCommand', {
      configurable: true,
      value: execCommand,
    });
    renderWorkspace();

    await user.click(screen.getByRole('button', { name: '更多操作' }));
    const copyYaml = screen.getByRole('menuitem', { name: '复制 YAML' });
    await user.click(copyYaml);

    expect(await screen.findByRole('alert')).toHaveTextContent('复制失败');
    expect(execCommand).toHaveBeenCalledWith('copy');
    expect(screen.queryByText('已复制')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '更多操作' }));
    await user.click(screen.getByRole('menuitem', { name: '复制 YAML' }));

    expect(await screen.findByRole('status')).toHaveTextContent('已复制');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('uses the inherited RPC target project for a selected downstream method favorite', async () => {
    const user = userEvent.setup();
    renderWorkspace();

    await user.click(
      screen.getByRole('treeitem', { name: /PaymentMapper#insert/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    await user.click(screen.getByRole('tab', { name: '详情' }));
    await user.click(screen.getByRole('button', { name: '收藏当前方法' }));

    expect(favorites.toggleFavorite).toHaveBeenCalledWith({
      id: 'favorite:method:payment:db-hash',
      type: 'method',
      title: 'PaymentMapper#insert',
      subtitle: 'PaymentMapper.java:1-10',
      href: '/chain/db-hash?project=payment',
    });
  });

  it('reads chain and downstream method favorite state with project-scoped ids', async () => {
    const chainFavoriteId = 'favorite:chain:gateway:entry-hash';
    const methodFavoriteId = 'favorite:method:payment:db-hash';
    favorites.isFavorited.mockImplementation(
      (id) => id === chainFavoriteId || id === methodFavoriteId
    );
    favorites.isFavoritePending.mockImplementation(
      (id) => id === chainFavoriteId || id === methodFavoriteId
    );
    const user = userEvent.setup();
    renderWorkspace();

    const chainFavorite = screen.getByRole('button', { name: '收藏链路' });
    expect(chainFavorite).toHaveAttribute('aria-pressed', 'true');
    expect(chainFavorite).toHaveAttribute('aria-busy', 'true');
    expect(chainFavorite).toBeDisabled();

    await user.click(
      screen.getByRole('treeitem', { name: /PaymentMapper#insert/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    await user.click(screen.getByRole('tab', { name: '详情' }));

    const methodFavorite = screen.getByRole('button', {
      name: '收藏当前方法',
    });
    expect(methodFavorite).toHaveAttribute('aria-pressed', 'true');
    expect(methodFavorite).toHaveAttribute('aria-busy', 'true');
    expect(methodFavorite).toBeDisabled();
    expect(methodFavorite).toHaveTextContent('取消收藏方法');
  });

  it('keeps the tree interactive after a header summary request fails', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      json: async () => ({ error: '摘要服务暂不可用' }),
    });
    vi.stubGlobal('fetch', fetchMock);
    renderWorkspace();

    await user.click(screen.getByRole('button', { name: '生成摘要' }));
    expect(screen.getByRole('tab', { name: '摘要' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    await waitFor(() => {
      expect(
        screen.getByText('摘要生成失败：摘要服务暂不可用')
      ).toBeInTheDocument();
    });
    await user.keyboard('{Escape}');
    await user.click(
      screen.getByRole('treeitem', { name: /PaymentMapper#insert/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));

    expect(fetchMock).toHaveBeenCalledWith('/api/summary', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ chain: document }),
    });
    expect(
      screen.getByRole('dialog', { name: '调用链证据' })
    ).toHaveTextContent('PaymentMapper#insert');
  });

  it('locates minimap evidence through the shared selection and tree handle', async () => {
    const user = userEvent.setup();
    renderWorkspace();

    await user.click(
      screen.getByRole('button', { name: '定位数据库 PaymentMapper#insert' })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));

    expect(
      screen.getByRole('dialog', { name: '调用链证据' })
    ).toHaveTextContent('PaymentMapper#insert');
  });

  it('removes the old permanent filter region and English eyebrow', () => {
    renderWorkspace();

    expect(
      screen.queryByRole('complementary', { name: '调用链筛选' })
    ).not.toBeInTheDocument();
    expect(screen.queryByText('Trace IDE · Chain Workspace')).not.toBeInTheDocument();
  });

  it('keeps exactly one live copy status while the workspace view changes', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    renderWorkspace();

    await user.click(
      screen.getByRole('treeitem', { name: /PaymentFacade#pay/ })
    );
    await user.click(screen.getByRole('button', { name: '证据' }));
    await user.click(screen.getByRole('tab', { name: '详情' }));
    await user.click(screen.getByRole('button', { name: '复制方法' }));
    await waitFor(() => {
      expect(
        screen
          .getAllByRole('status')
          .filter((status) => status.textContent?.includes('已复制'))
      ).toHaveLength(1);
    });
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: '拓扑视图' }));

    expect(writeText).toHaveBeenCalledWith('PaymentFacade#pay');
    expect(
      screen
        .getAllByRole('status')
        .filter((status) => status.textContent?.includes('已复制'))
    ).toHaveLength(1);
  });
});
