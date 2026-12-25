// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ImpactPage from '../page';

const { searchParamsState, routerPush, routerReplace, useWorkbenchDataMock, usePresetsMock } = vi.hoisted(() => ({
  searchParamsState: { value: new URLSearchParams() },
  routerPush: vi.fn(),
  routerReplace: vi.fn(),
  useWorkbenchDataMock: vi.fn(),
  usePresetsMock: vi.fn(),
}));

vi.mock('next/navigation', () => ({
  useSearchParams: () => searchParamsState.value,
  useRouter: () => ({ push: routerPush, replace: routerReplace }),
}));

vi.mock('@/components/AppLayout', () => ({
  AppLayout: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));

vi.mock('@/components/workbench/WorkbenchShell', () => ({
  WorkbenchShell: ({
    children,
    mainLabel,
    context,
    header,
    inspector,
  }: {
    children: ReactNode;
    mainLabel: string;
    context?: ReactNode;
    header?: ReactNode;
    inspector?: ReactNode;
  }) => (
    <div>
      {context}
      {header}
      <main aria-label={mainLabel}>{children}</main>
      {inspector}
    </div>
  ),
}));

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => useWorkbenchDataMock(),
}));

vi.mock('@/hooks/usePresets', () => ({
  usePresets: () => usePresetsMock(),
}));

vi.mock('@/components/ProjectSelector', () => ({
  ProjectSelector: () => <div>项目筛选</div>,
}));

vi.mock('@/components/MethodSearch', () => ({
  MethodSearch: ({ onSelect }: { onSelect: (method: { methodHash: string; project: string }) => void }) => (
    <button type="button" onClick={() => onSelect({ methodHash: 'fixture-selected', project: 'payment' })}>
      选择测试方法
    </button>
  ),
}));

const impactData = {
  success: true,
  targets: [{ methodHash: 'fixture-target', simpleClassName: 'OrderService', methodName: 'submit', project: 'order-core' }],
  entries: [],
  crossProjectEntries: [],
  potentialEntries: [],
  stats: { targetCount: 1, totalEntries: 0, httpCount: 0, dubboCount: 0, jobCount: 0, potentialCount: 0, projectsAffected: ['order-core'] },
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function requestedUrls(fetchMock: ReturnType<typeof vi.fn>) {
  const calls = fetchMock.mock.calls as unknown as Array<[input: RequestInfo | URL]>;
  return calls.map(([input]) => new URL(String(input), 'http://localhost'));
}

function impactRequests(fetchMock: ReturnType<typeof vi.fn>) {
  return requestedUrls(fetchMock).filter((url) => url.pathname === '/api/impact');
}

function renderPage(params: string) {
  searchParamsState.value = new URLSearchParams(params);
  return render(<ImpactPage />);
}

function installImpactFetch() {
  const fetchMock = vi.fn(() => Promise.resolve(new Response(JSON.stringify(impactData))));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

beforeEach(() => {
  routerPush.mockReset();
  routerReplace.mockReset();
  useWorkbenchDataMock.mockReturnValue({
    projects: [{ key: 'gateway', label: 'Gateway' }, { key: 'order-core', label: 'Order Core' }],
    stats: null,
    presets: [],
    loading: false,
    error: null,
    getPreference: vi.fn(() => null),
    setPreference: vi.fn(),
    savePresets: vi.fn(),
    refresh: vi.fn(),
  });
  usePresetsMock.mockReturnValue({
    presets: [],
    selectedProjects: new Set(['order-core']),
    isAllSelected: false,
    toggleProject: vi.fn(),
    toggleAll: vi.fn(),
    applyPreset: vi.fn(),
    matchingPreset: vi.fn(),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('ImpactPage', () => {
  it('uses the URL maxDepth when it fetches impact data', async () => {
    const fetchMock = installImpactFetch();

    renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');

    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));
    expect(impactRequests(fetchMock)[0].searchParams.get('maxDepth')).toBe('20');
  });

  it.each([
    ['99', '30'],
    ['bad', '15'],
  ])('normalizes maxDepth=%s to %s', async (input, expected) => {
    const fetchMock = installImpactFetch();

    renderPage(`methodHash=fixture-target&project=order-core&maxDepth=${input}`);

    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));
    expect(impactRequests(fetchMock)[0].searchParams.get('maxDepth')).toBe(expected);
  });

  it('updates the URL and refetches when analysis depth changes without fetching no-query methods', async () => {
    const user = userEvent.setup();
    const fetchMock = installImpactFetch();

    renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');

    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));
    await user.selectOptions(await screen.findByRole('combobox', { name: '分析深度' }), '10');

    await waitFor(() => expect(routerReplace).toHaveBeenCalledWith(
      '/impact?methodHash=fixture-target&project=order-core&maxDepth=10',
      { scroll: false },
    ));
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(2));
    expect(impactRequests(fetchMock)[1].searchParams.get('maxDepth')).toBe('10');
    expect(requestedUrls(fetchMock).map((url) => url.pathname)).not.toContain('/api/methods');
  });

  it('keeps the newest depth response when an earlier analysis resolves late', async () => {
    const user = userEvent.setup();
    const initial = deferred<Response>();
    const newest = deferred<Response>();
    const fetchMock = vi.fn()
      .mockReturnValueOnce(initial.promise)
      .mockReturnValueOnce(newest.promise);
    vi.stubGlobal('fetch', fetchMock);

    renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));
    await user.selectOptions(await screen.findByRole('combobox', { name: '分析深度' }), '10');
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(2));

    await act(async () => {
      newest.resolve(new Response(JSON.stringify({
        ...impactData,
        targets: [{ ...impactData.targets[0], simpleClassName: 'NewestService' }],
      })));
    });
    expect(await screen.findByText('NewestService#submit')).toBeInTheDocument();

    await act(async () => {
      initial.resolve(new Response(JSON.stringify({
        ...impactData,
        targets: [{ ...impactData.targets[0], simpleClassName: 'StaleService' }],
      })));
    });
    await waitFor(() => expect(screen.queryByText('StaleService#submit')).not.toBeInTheDocument());
    expect(screen.getByText('NewestService#submit')).toBeInTheDocument();
  });

  it('makes a selected method the current URL target for depth changes', async () => {
    const user = userEvent.setup();
    const fetchMock = installImpactFetch();

    renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));

    await user.click(screen.getByRole('button', { name: '选择测试方法' }));
    await waitFor(() => expect(routerPush).toHaveBeenCalledWith(
      '/impact?methodHash=fixture-selected&project=payment&maxDepth=20',
      { scroll: false },
    ));
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(2));
    expect(impactRequests(fetchMock)[1].searchParams.get('methodHash')).toBe('fixture-selected');
    expect(impactRequests(fetchMock)[1].searchParams.get('project')).toBe('payment');

    await user.selectOptions(screen.getByRole('combobox', { name: '分析深度' }), '10');
    await waitFor(() => expect(routerReplace).toHaveBeenCalledWith(
      '/impact?methodHash=fixture-selected&project=payment&maxDepth=10',
      { scroll: false },
    ));
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(3));
    expect(impactRequests(fetchMock)[2].searchParams.get('methodHash')).toBe('fixture-selected');
    expect(impactRequests(fetchMock)[2].searchParams.get('project')).toBe('payment');
    expect(impactRequests(fetchMock)[2].searchParams.get('maxDepth')).toBe('10');
  });

  it('retries the target selected after the initial URL bootstrap', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn()
      .mockResolvedValueOnce(new Response(JSON.stringify(impactData)))
      .mockResolvedValueOnce(new Response(JSON.stringify({ success: false, error: 'selected target failed' }), { status: 500 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(impactData)));
    vi.stubGlobal('fetch', fetchMock);

    renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));
    await user.click(screen.getByRole('button', { name: '选择测试方法' }));
    await screen.findByRole('button', { name: '重试影响面分析' });

    await user.click(screen.getByRole('button', { name: '重试影响面分析' }));
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(3));
    expect(impactRequests(fetchMock)[2].searchParams.get('methodHash')).toBe('fixture-selected');
    expect(impactRequests(fetchMock)[2].searchParams.get('project')).toBe('payment');
  });

  it('clears and invalidates the previous analysis when the URL loses its target', async () => {
    const pending = deferred<Response>();
    const fetchMock = vi.fn(() => pending.promise);
    vi.stubGlobal('fetch', fetchMock);

    const view = renderPage('methodHash=fixture-target&project=order-core&maxDepth=20');
    await waitFor(() => expect(impactRequests(fetchMock)).toHaveLength(1));

    searchParamsState.value = new URLSearchParams('maxDepth=20');
    view.rerender(<ImpactPage />);
    expect(await screen.findByRole('heading', { name: '选择目标方法' })).toBeInTheDocument();

    await act(async () => {
      pending.resolve(new Response(JSON.stringify({
        ...impactData,
        targets: [{ ...impactData.targets[0], simpleClassName: 'StaleService' }],
      })));
    });
    await waitFor(() => expect(screen.queryByText('StaleService#submit')).not.toBeInTheDocument());
    expect(impactRequests(fetchMock)).toHaveLength(1);
  });
});
