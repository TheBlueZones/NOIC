// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { StrictMode, Suspense, type ComponentProps, type ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChainDetailPage from '../page';
import type { ChainWorkspace } from '@/components/chain/ChainWorkspace';
import type { CallChainDoc } from '@/types/dsl';

const {
  errorStatePropsHistory,
  navigation,
  routerReplace,
  setPreferenceMock,
  latestWorkspaceProps,
  useWorkbenchDataMock,
  workspacePropsHistory,
} = vi.hoisted(() => ({
  errorStatePropsHistory: { current: [] as Array<{ description: string }> },
  navigation: {
    searchParams: new URLSearchParams(),
    pathname: '/chain/entry-hash',
  },
  routerReplace: vi.fn(),
  setPreferenceMock: vi.fn(),
  latestWorkspaceProps: { current: null as ComponentProps<typeof ChainWorkspace> | null },
  useWorkbenchDataMock: vi.fn(),
  workspacePropsHistory: { current: [] as ComponentProps<typeof ChainWorkspace>[] },
}));

vi.mock('next/navigation', () => ({
  useSearchParams: () => navigation.searchParams,
  usePathname: () => navigation.pathname,
  useRouter: () => ({ replace: routerReplace }),
}));

vi.mock('@/components/AppLayout', () => ({
  AppLayout: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));

vi.mock('@/components/ui/ErrorState', () => ({
  ErrorState: ({
    description,
    onRetry,
    retryLabel,
    title,
  }: {
    description: string;
    onRetry: () => void;
    retryLabel: string;
    title: string;
  }) => {
    errorStatePropsHistory.current.push({ description });
    return (
      <section role="alert">
        <p>{title}</p>
        <p>{description}</p>
        <button type="button" onClick={onRetry}>{retryLabel}</button>
      </section>
    );
  },
}));

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => useWorkbenchDataMock(),
}));

vi.mock('@/components/chain/ChainWorkspace', () => ({
  ChainWorkspace: (props: ComponentProps<typeof ChainWorkspace>) => {
    latestWorkspaceProps.current = props;
    workspacePropsHistory.current.push(props);
    return (
      <section aria-label="链路工作台测试替身">
        <button type="button" onClick={() => props.onUrlPatch({ view: 'topology' })}>切换拓扑</button>
        <button type="button" onClick={() => props.onUrlPatch({ panel: 'yaml' })}>打开 YAML</button>
        <button type="button" onClick={() => props.onUrlPatch({ panel: null })}>关闭 YAML</button>
        <button type="button" onClick={() => props.onUrlPatch({ evidence: 'pinned' })}>固定证据</button>
        <button type="button" onClick={() => props.onUrlPatch({ evidence: null })}>取消固定证据</button>
        <button
          type="button"
          onClick={() => {
            props.onUrlPatch({ view: 'topology' });
            props.onUrlPatch({ evidence: 'pinned' });
          }}
        >
          快速组合更新
        </button>
      </section>
    );
  },
}));

const document: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:post',
    path: '/orders',
    handler: 'OrderController#create',
    file: 'OrderController.java:1-10',
    methodHash: 'entry-hash',
  },
  chain: [],
};

function fulfilledRouteParams(id: string): Promise<{ id: string }> {
  return Object.assign(Promise.resolve({ id }), {
    status: 'fulfilled',
    value: { id },
  }) as Promise<{ id: string }>;
}

const routeParams = fulfilledRouteParams('entry-hash');

function chainRequests(fetchMock: ReturnType<typeof vi.fn>) {
  return fetchMock.mock.calls.filter(([input]) => String(input).startsWith('/api/chain?'));
}

// The page also fetches the additive code-logic projection once; tests that
// sequence chain responses with mockImplementationOnce route that fetch to a
// terminal failure so chain call ordering stays explicit.
const codeLogicUnavailable = () =>
  Promise.resolve(new Response(JSON.stringify({ error: { code: 'snapshot-not-found' } }), { status: 404 }));

function routeFetchMock(
  chainHandler: (callIndex: number) => Promise<Response> | Response
) {
  let chainCallIndex = 0;
  return vi.fn((input: RequestInfo | URL) => {
    if (String(input).startsWith('/api/chain?')) {
      chainCallIndex += 1;
      return Promise.resolve(chainHandler(chainCallIndex));
    }
    return codeLogicUnavailable();
  });
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, reject, resolve };
}

async function renderPage({ strict = false }: { strict?: boolean } = {}) {
  const page = (
    <Suspense fallback={<span>页面加载中</span>}>
      <ChainDetailPage params={routeParams} />
    </Suspense>
  );
  const result = render(
    strict ? <StrictMode>{page}</StrictMode> : page,
  );
  await act(async () => {
    await routeParams;
  });
  return result;
}

beforeEach(() => {
  navigation.searchParams = new URLSearchParams('project=gateway&uri=%2Forders');
  navigation.pathname = '/chain/entry-hash';
  routerReplace.mockReset();
  setPreferenceMock.mockReset();
  setPreferenceMock.mockResolvedValue(undefined);
  latestWorkspaceProps.current = null;
  workspacePropsHistory.current = [];
  errorStatePropsHistory.current = [];
  window.history.replaceState({}, '', '/chain/entry-hash?project=gateway&uri=%2Forders');
  useWorkbenchDataMock.mockReturnValue({
    loading: false,
    error: null,
    getPreference: vi.fn((key: string) => ({
      'ui.workbench.defaultChainView': 'tree',
      'call-chain.keyNodeTags': '["rpc:dubbo","db:insert"]',
      'ui.workbench.contextCollapsed': 'false',
      'ui.workbench.evidenceCollapsed': 'false',
    }[key] ?? null)),
    setPreference: setPreferenceMock,
  });
});

afterEach(() => vi.unstubAllGlobals());

describe('ChainDetailPage', () => {
  it('deduplicates the same pending route request across React StrictMode replay', async () => {
    const pendingResponse = deferred<Response>();
    const fetchMock = vi.fn(() => pendingResponse.promise);
    vi.stubGlobal('fetch', fetchMock);

    const { unmount } = await renderPage({ strict: true });

    expect(chainRequests(fetchMock)).toHaveLength(1);

    await act(async () => {
      pendingResponse.resolve(new Response(JSON.stringify({ success: true, chain: document })));
      await pendingResponse.promise;
    });
    expect(await screen.findByRole('region', { name: '链路工作台测试替身' })).toBeInTheDocument();
    unmount();
  });

  it('never renders a resolved route A document under a pending route B identity', async () => {
    const routeAResponse = deferred<Response>();
    const routeBResponse = deferred<Response>();
    const routeBDocument: CallChainDoc = {
      ...document,
      entry: {
        ...document.entry,
        handler: 'PaymentController#create',
      },
    };
    const fetchMock = routeFetchMock((callIndex) =>
      callIndex === 1 ? routeAResponse.promise : routeBResponse.promise
    );
    vi.stubGlobal('fetch', fetchMock);

    const { rerender, unmount } = await renderPage();
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(1));

    await act(async () => {
      routeAResponse.resolve(new Response(JSON.stringify({ success: true, chain: document })));
      await routeAResponse.promise;
    });
    expect(await screen.findByRole('region', { name: '链路工作台测试替身' })).toBeInTheDocument();

    workspacePropsHistory.current = [];
    navigation.searchParams = new URLSearchParams('project=payment&uri=%2Fpayments');
    window.history.replaceState({}, '', '/chain/entry-hash?project=payment&uri=%2Fpayments');
    rerender(
      <Suspense fallback={<span>页面加载中</span>}>
        <ChainDetailPage params={fulfilledRouteParams('entry-hash')} />
      </Suspense>,
    );

    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(2));
    expect(workspacePropsHistory.current.some((props) => (
      props.project === 'payment'
      && props.uri === '/payments'
      && props.document.entry.handler === document.entry.handler
    ))).toBe(false);
    expect(screen.getByRole('status', { name: '正在加载调用链' })).toBeInTheDocument();

    await act(async () => {
      routeBResponse.resolve(new Response(JSON.stringify({ success: true, chain: routeBDocument })));
      await routeBResponse.promise;
    });
    await waitFor(() => expect(latestWorkspaceProps.current).toMatchObject({
      chainId: 'entry-hash',
      document: routeBDocument,
      project: 'payment',
      uri: '/payments',
    }));
    unmount();
  });

  it('does not render the previous error while a retry identity is pending', async () => {
    const retryResponse = deferred<Response>();
    const user = userEvent.setup();
    const fetchMock = routeFetchMock((callIndex) =>
      callIndex === 1
        ? new Response(JSON.stringify({ success: false, error: '链路不可用' }), { status: 503 })
        : retryResponse.promise
    );
    vi.stubGlobal('fetch', fetchMock);

    const { unmount } = await renderPage();
    expect(await screen.findByRole('alert')).toHaveTextContent('链路不可用');

    errorStatePropsHistory.current = [];
    await user.click(screen.getByRole('button', { name: '重试加载链路' }));

    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(2));
    expect(errorStatePropsHistory.current).toHaveLength(0);
    expect(screen.getByRole('status', { name: '正在加载调用链' })).toBeInTheDocument();

    await act(async () => {
      retryResponse.resolve(new Response(JSON.stringify({ success: true, chain: document })));
      await retryResponse.promise;
    });
    expect(await screen.findByRole('region', { name: '链路工作台测试替身' })).toBeInTheDocument();
    unmount();
  });

  it('aborts a pending request on unmount and releases its identity for the next mount', async () => {
    const abandonedResponse = deferred<Response>();
    const nextMountResponse = deferred<Response>();
    const fetchMock = routeFetchMock((callIndex) =>
      callIndex === 1 ? abandonedResponse.promise : nextMountResponse.promise
    );
    vi.stubGlobal('fetch', fetchMock);

    const firstMount = await renderPage();
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(1));
    const firstSignal = (chainRequests(fetchMock)[0][1] as RequestInit).signal as AbortSignal;
    firstMount.unmount();

    await waitFor(() => expect(firstSignal.aborted).toBe(true));

    const secondMount = await renderPage();
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(2));

    await act(async () => {
      nextMountResponse.resolve(new Response(JSON.stringify({ success: true, chain: document })));
      await nextMountResponse.promise;
    });
    expect(await screen.findByRole('region', { name: '链路工作台测试替身' })).toBeInTheDocument();
    secondMount.unmount();
  });

  it('fetches once for route identity and keeps view/YAML/evidence URL updates out of the fetch key', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue(new Response(JSON.stringify({ success: true, chain: document })));
    vi.stubGlobal('fetch', fetchMock);

    const { rerender } = await renderPage();
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(1));
    expect(new URL(String(chainRequests(fetchMock)[0][0]), 'http://localhost').searchParams).toMatchObject({});
    expect(latestWorkspaceProps.current).toMatchObject({
      chainId: 'entry-hash',
      project: 'gateway',
      uri: '/orders',
      defaultView: 'tree',
      defaultEvidence: 'pinned',
    });

    await user.click(await screen.findByRole('button', { name: '切换拓扑' }));
    expect(routerReplace).toHaveBeenLastCalledWith(
      '/chain/entry-hash?project=gateway&uri=%2Forders&view=topology',
      { scroll: false },
    );
    await user.click(screen.getByRole('button', { name: '打开 YAML' }));
    await user.click(screen.getByRole('button', { name: '关闭 YAML' }));
    await user.click(screen.getByRole('button', { name: '固定证据' }));
    await user.click(screen.getByRole('button', { name: '取消固定证据' }));
    expect(chainRequests(fetchMock)).toHaveLength(1);

    navigation.searchParams = new URLSearchParams('project=payment&uri=%2Forders');
    rerender(
      <Suspense fallback={<span>页面加载中</span>}>
        <ChainDetailPage params={routeParams} />
      </Suspense>,
    );
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(2));
    expect(new URL(String(chainRequests(fetchMock)[1][0]), 'http://localhost').searchParams.get('project')).toBe('payment');
  });

  it('passes initial evidence and selected-node URL state without changing request identity', async () => {
    navigation.searchParams = new URLSearchParams(
      'project=gateway&uri=%2Forders&view=tree&evidence=pinned&node=r0&nodeHash=rpc-hash'
    );
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ success: true, chain: document }))
    );
    vi.stubGlobal('fetch', fetchMock);

    await renderPage();

    await waitFor(() => expect(latestWorkspaceProps.current).toMatchObject({
      urlState: {
        view: 'tree',
        evidence: 'pinned',
        node: 'r0',
        nodeHash: 'rpc-hash',
      },
      defaultEvidence: 'pinned',
    }));
    expect(chainRequests(fetchMock)).toHaveLength(1);
  });

  it('accumulates same-render rapid URL patches from the latest replacement', async () => {
    const user = userEvent.setup();
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ success: true, chain: document }))
      )
    );
    await renderPage();

    await user.click(
      await screen.findByRole('button', { name: '快速组合更新' })
    );

    expect(routerReplace).toHaveBeenNthCalledWith(
      2,
      '/chain/entry-hash?project=gateway&uri=%2Forders&view=topology&evidence=pinned',
      { scroll: false }
    );
  });

  it('updates the workspace href immediately from accumulated URL patches', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ success: true, chain: document }))
      )
    );
    await renderPage();
    await waitFor(() => expect(latestWorkspaceProps.current).not.toBeNull());

    act(() => {
      latestWorkspaceProps.current?.onUrlPatch({ view: 'topology' });
      latestWorkspaceProps.current?.onUrlPatch({ evidence: 'pinned' });
    });

    expect(navigation.searchParams.toString()).toBe('project=gateway&uri=%2Forders');
    expect(latestWorkspaceProps.current?.currentHref).toBe(
      '/chain/entry-hash?project=gateway&uri=%2Forders&view=topology&evidence=pinned'
    );
  });

  it('maps the legacy evidence collapse preference in both directions', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ success: true, chain: document }))
      )
    );
    await renderPage();
    await waitFor(() => expect(latestWorkspaceProps.current).not.toBeNull());

    act(() => latestWorkspaceProps.current?.onDefaultEvidenceChange('pinned'));
    act(() => latestWorkspaceProps.current?.onDefaultEvidenceChange(undefined));

    expect(setPreferenceMock).toHaveBeenNthCalledWith(
      1,
      'ui.workbench.evidenceCollapsed',
      'false'
    );
    expect(setPreferenceMock).toHaveBeenNthCalledWith(
      2,
      'ui.workbench.evidenceCollapsed',
      'true'
    );
  });

  it('renders a retryable error state without retaining an old chain', async () => {
    const user = userEvent.setup();
    const fetchMock = routeFetchMock((callIndex) =>
      callIndex === 1
        ? new Response(JSON.stringify({ success: false, error: '链路不可用' }), { status: 503 })
        : new Response(JSON.stringify({ success: true, chain: document }))
    );
    vi.stubGlobal('fetch', fetchMock);

    await renderPage();
    expect(await screen.findByText('链路加载失败')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '重试加载链路' }));
    await waitFor(() => expect(chainRequests(fetchMock)).toHaveLength(2));
    expect(await screen.findByRole('region', { name: '链路工作台测试替身' })).toBeInTheDocument();
  });
});
