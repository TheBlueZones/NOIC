// @vitest-environment jsdom

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AnchorHTMLAttributes, ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppLayout } from '@/components/AppLayout';
import { WorkbenchDataProvider } from '@/components/workbench/WorkbenchDataProvider';
import { HomeWorkspace } from '../HomeWorkspace';

const { pathnameState, routerPush } = vi.hoisted(() => ({
  pathnameState: { value: '/' },
  routerPush: vi.fn(),
}));

vi.mock('next/navigation', () => ({
  usePathname: () => pathnameState.value,
  useRouter: () => ({ push: routerPush }),
}));

vi.mock('next/link', () => ({
  default: ({ href, children, ...props }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; children: ReactNode }) => (
    <a href={href} {...props}>{children}</a>
  ),
}));

interface FetchFixtureOptions {
  projects?: Array<{ key: string; label: string }>;
  stats?: { controllers: number; methods: number; calls: number };
  preferences?: Record<string, string | null>;
  favorites?: Array<{
    id: string;
    type: 'chain' | 'method' | 'table' | 'impact';
    title: string;
    subtitle?: string;
    href: string;
  }>;
  search?: (query: string) => Promise<Response> | Response;
  preferenceRead?: (key: string) => Promise<Response> | Response;
  preferenceWrite?: (key: string, value: string) => Promise<Response> | Response;
}

function jsonResponse(payload: unknown, ok = true) {
  return {
    ok,
    json: vi.fn().mockResolvedValue(payload),
  } as unknown as Response;
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function installFetchFixture(options: FetchFixtureOptions = {}) {
  const preferences = new Map<string, string | null>(Object.entries(options.preferences ?? {}));
  const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const rawUrl = typeof input === 'string' ? input : input.toString();
    const url = new URL(rawUrl, 'http://localhost');

    if (url.pathname === '/api/methods' && url.search === '') {
      return Promise.resolve(jsonResponse({
        success: true,
        projects: options.projects ?? [
          { key: 'gateway', label: 'Gateway' },
          { key: 'order-core', label: 'Order Core' },
        ],
        stats: options.stats ?? { controllers: 12, methods: 340, calls: 890 },
      }));
    }

    if (url.pathname === '/api/methods') {
      const query = url.searchParams.get('q') ?? '';
      return Promise.resolve(options.search?.(query) ?? jsonResponse({ success: true, methods: [] }));
    }

    if (url.pathname === '/api/preferences' && (init?.method ?? 'GET') === 'POST') {
      const body = JSON.parse(String(init?.body)) as { key: string; value: string };
      preferences.set(body.key, body.value);
      return Promise.resolve(
        options.preferenceWrite?.(body.key, body.value)
        ?? jsonResponse({ success: true }),
      );
    }

    if (url.pathname === '/api/preferences') {
      const key = url.searchParams.get('key') ?? '';
      return Promise.resolve(
        options.preferenceRead?.(key)
        ?? jsonResponse({ success: true, value: preferences.get(key) ?? null }),
      );
    }

    if (url.pathname === '/api/favorites' && init?.method === 'DELETE') {
      return Promise.resolve(jsonResponse({ success: true }));
    }

    if (url.pathname === '/api/favorites') {
      return Promise.resolve(jsonResponse({ favorites: options.favorites ?? [] }));
    }

    throw new Error(`Unexpected request: ${rawUrl}`);
  });
  vi.stubGlobal('fetch', fetchMock);
  return { fetchMock, preferences };
}

function renderWorkspace({ withLayout = false }: { withLayout?: boolean } = {}) {
  const workspace = <HomeWorkspace />;
  return render(
    <WorkbenchDataProvider>
      {withLayout ? <AppLayout>{workspace}</AppLayout> : workspace}
    </WorkbenchDataProvider>,
  );
}

async function focusedSearchInput() {
  const input = await screen.findByRole('combobox', { name: '搜索方法、类、URI 或表' });
  await waitFor(() => expect(input).toHaveFocus());
  return input;
}

beforeEach(() => {
  pathnameState.value = '/';
  routerPush.mockReset();
  document.documentElement.classList.remove('dark');
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('HomeWorkspace', () => {
  it('focuses search first and supports listbox arrows, Enter navigation, and Escape reset', async () => {
    const user = userEvent.setup();
    installFetchFixture({
      search: () => jsonResponse({ success: true, methods: [
        { project: 'gateway', methodHash: 'first', simpleClassName: 'OrderController', methodName: 'create' },
        { project: 'order-core', methodHash: 'second', simpleClassName: 'OrderService', methodName: 'submit' },
      ] }),
    });
    renderWorkspace();

    const input = await focusedSearchInput();
    await user.type(input, 'create order{Enter}');
    const listbox = await screen.findByRole('listbox', { name: '方法搜索结果' });
    const firstOption = screen.getByRole('option', { name: /OrderController\.create/ });
    expect(firstOption).toHaveAttribute('aria-selected', 'true');
    expect(firstOption).toHaveAttribute('tabindex', '-1');

    await user.tab();
    expect(screen.getByRole('button', { name: '搜索' })).toHaveFocus();
    input.focus();

    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('option', { name: /OrderService\.submit/ })).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{Escape}');
    expect(listbox).not.toBeInTheDocument();
    expect(input).toHaveValue('create order');

    await user.keyboard('{Enter}');
    await screen.findByRole('listbox', { name: '方法搜索结果' });
    await user.keyboard('{ArrowUp}{Enter}');
    expect(routerPush).toHaveBeenCalledWith('/chain/second?project=order-core');
  });

  it('sends trimmed queries with limit 50 and the exact current project parameter', async () => {
    const user = userEvent.setup();
    const { fetchMock } = installFetchFixture({
      preferences: { 'search.selectedProjects': 'gateway' },
      search: () => jsonResponse({ success: true, methods: [] }),
    });
    renderWorkspace();

    const input = await focusedSearchInput();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Gateway' })).toHaveAttribute('aria-pressed', 'true'));
    await user.type(input, '  submit order  {Enter}');

    await waitFor(() => expect(fetchMock).toHaveBeenCalledWith(
      '/api/methods?q=submit+order&limit=50&projects=gateway',
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    ));
  });

  it('routes t: and tf: grammar without issuing a method query', async () => {
    const user = userEvent.setup();
    const { fetchMock } = installFetchFixture();
    renderWorkspace();
    const input = await focusedSearchInput();

    await user.type(input, 't: t_order{Enter}');
    expect(routerPush).toHaveBeenLastCalledWith('/tables?table=t_order');
    await user.clear(input);
    await user.type(input, 'tf: order_id{Enter}');
    expect(routerPush).toHaveBeenLastCalledWith('/tables?q=order_id');

    expect(fetchMock.mock.calls.filter(([request]) => {
      const url = String(request);
      return url.startsWith('/api/methods?');
    })).toHaveLength(0);
  });

  it('keeps search.history compatible, de-duplicates entries, and caps writes at ten', async () => {
    const user = userEvent.setup();
    const history = Array.from({ length: 10 }, (_, index) => `query-${index}`);
    const { fetchMock } = installFetchFixture({
      preferences: { 'search.history': JSON.stringify(history) },
      search: () => jsonResponse({ success: true, methods: [] }),
    });
    renderWorkspace();

    expect(await screen.findByRole('button', { name: '再次搜索 query-5' })).toBeInTheDocument();
    const input = await focusedSearchInput();
    await user.type(input, 'query-5{Enter}');

    await waitFor(() => {
      const historyWrite = fetchMock.mock.calls.find(([request, init]) => {
        if (String(request) !== '/api/preferences' || init?.method !== 'POST') return false;
        const body = JSON.parse(String(init.body)) as { key: string };
        return body.key === 'search.history';
      });
      expect(historyWrite).toBeDefined();
      const body = JSON.parse(String(historyWrite?.[1]?.body)) as { key: string; value: string };
      const saved = JSON.parse(body.value) as string[];
      expect(body.key).toBe('search.history');
      expect(saved).toHaveLength(10);
      expect(saved[0]).toBe('query-5');
      expect(saved.filter((item) => item === 'query-5')).toHaveLength(1);
    });
  });

  it('serializes history snapshots so an older write cannot finish after a newer state', async () => {
    const firstWrite = deferred<Response>();
    const secondWrite = deferred<Response>();
    let writeCount = 0;
    const { fetchMock } = installFetchFixture({
      search: () => jsonResponse({ success: true, methods: [] }),
      preferenceWrite: (key) => {
        if (key !== 'search.history') return jsonResponse({ success: true });
        writeCount += 1;
        return writeCount === 1 ? firstWrite.promise : secondWrite.promise;
      },
    });
    renderWorkspace();
    const input = await focusedSearchInput();

    fireEvent.change(input, { target: { value: 'first' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.change(input, { target: { value: 'second' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    const historyWrites = () => fetchMock.mock.calls.filter(([request, init]) => {
      if (String(request) !== '/api/preferences' || init?.method !== 'POST') return false;
      const body = JSON.parse(String(init.body)) as { key: string };
      return body.key === 'search.history';
    });
    await waitFor(() => expect(historyWrites()).toHaveLength(1));
    expect(JSON.parse(String(historyWrites()[0][1]?.body))).toEqual({
      key: 'search.history',
      value: JSON.stringify(['first']),
    });

    await act(async () => {
      firstWrite.resolve(jsonResponse({ success: true }));
      await Promise.resolve();
    });
    await waitFor(() => expect(historyWrites()).toHaveLength(2));
    expect(JSON.parse(String(historyWrites()[1][1]?.body))).toEqual({
      key: 'search.history',
      value: JSON.stringify(['second', 'first']),
    });
    secondWrite.resolve(jsonResponse({ success: true }));
  });

  it('keeps history usable and continues the write queue after a POST failure', async () => {
    let historyWriteCount = 0;
    const { fetchMock } = installFetchFixture({
      search: () => jsonResponse({ success: true, methods: [] }),
      preferenceWrite: (key) => {
        if (key !== 'search.history') return jsonResponse({ success: true });
        historyWriteCount += 1;
        return historyWriteCount === 1
          ? Promise.reject(new Error('history storage unavailable'))
          : jsonResponse({ success: true });
      },
    });
    renderWorkspace();
    const input = await focusedSearchInput();

    fireEvent.change(input, { target: { value: 'first' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.change(input, { target: { value: 'second' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    expect(await screen.findByRole('button', { name: '再次搜索 second' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '再次搜索 first' })).toBeInTheDocument();
    await waitFor(() => expect(fetchMock.mock.calls.filter(([request, init]) => {
      if (String(request) !== '/api/preferences' || init?.method !== 'POST') return false;
      const body = JSON.parse(String(init.body)) as { key: string };
      return body.key === 'search.history';
    })).toHaveLength(2));
  });

  it('does not search methods until the saved project selection has hydrated', async () => {
    const selectionRead = deferred<Response>();
    const { fetchMock } = installFetchFixture({
      search: () => jsonResponse({ success: true, methods: [] }),
      preferenceRead: (key) => key === 'search.selectedProjects'
        ? selectionRead.promise
        : jsonResponse({ success: true, value: null }),
    });
    renderWorkspace();
    const input = await focusedSearchInput();
    await screen.findByRole('button', { name: 'Gateway' });

    fireEvent.change(input, { target: { value: 'submit order' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(fetchMock.mock.calls.filter(([request]) => String(request).startsWith('/api/methods?'))).toHaveLength(0);

    await act(async () => {
      selectionRead.resolve(jsonResponse({ success: true, value: 'gateway' }));
      await Promise.resolve();
    });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Gateway' })).toHaveAttribute('aria-pressed', 'true'));

    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledWith(
      '/api/methods?q=submit+order&limit=50&projects=gateway',
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    ));
  });

  it('keeps favorites navigable and removable', async () => {
    const user = userEvent.setup();
    const { fetchMock } = installFetchFixture({
      favorites: [{
        id: 'favorite-chain',
        type: 'chain',
        title: 'OrderService.submit',
        subtitle: 'order-core',
        href: '/chain/order-submit?project=order-core',
      }],
    });
    renderWorkspace();

    const favorite = await screen.findByRole('link', { name: /OrderService\.submit/ });
    expect(favorite).toHaveAttribute('href', '/chain/order-submit?project=order-core');
    await user.click(screen.getByRole('button', { name: '移除收藏 OrderService.submit' }));
    await waitFor(() => expect(favorite).not.toBeInTheDocument());
    expect(fetchMock).toHaveBeenCalledWith('/api/favorites?id=favorite-chain', { method: 'DELETE' });
  });

  it('retains an empty query result and offers a concrete relaxation action', async () => {
    const user = userEvent.setup();
    installFetchFixture({ search: () => jsonResponse({ success: true, methods: [] }) });
    renderWorkspace();
    const input = await focusedSearchInput();

    await user.type(input, 'missingMethod{Enter}');
    expect(await screen.findByText('未找到匹配的方法')).toBeInTheDocument();
    expect(input).toHaveValue('missingMethod');
    await user.click(screen.getByRole('button', { name: '精简搜索词' }));
    expect(input).toHaveFocus();
    expect(input).toHaveValue('missingMethod');
  });

  it('shows DB_BASE_PATH guidance for a missing dataset and keeps stats auxiliary', async () => {
    installFetchFixture({ projects: [], stats: { controllers: 0, methods: 0, calls: 0 } });
    renderWorkspace();

    expect(await screen.findByText(/DB_BASE_PATH/)).toBeInTheDocument();
    expect(screen.queryByRole('option')).not.toBeInTheDocument();

    const user = userEvent.setup();
    const input = await focusedSearchInput();
    await user.type(input, 'anything{Enter}');
    expect(screen.queryByRole('listbox', { name: '方法搜索结果' })).not.toBeInTheDocument();
    expect(screen.getByText(/DB_BASE_PATH/)).toBeInTheDocument();
  });

  it('presents provider statistics as one dashboard link instead of hero cards', async () => {
    installFetchFixture({ stats: { controllers: 12, methods: 340, calls: 890 } });
    renderWorkspace();

    const dashboardLink = await screen.findByRole('link', { name: /查看数据概览.*12.*340.*890/ });
    expect(dashboardLink).toHaveAttribute('href', '/dashboard');
    expect(screen.getAllByRole('link', { name: /查看数据概览/ })).toHaveLength(1);
  });

  it('does not let a late old response replace a newer result', async () => {
    const first = deferred<Response>();
    const second = deferred<Response>();
    installFetchFixture({
      search: (query) => query === 'first' ? first.promise : second.promise,
    });
    renderWorkspace();
    const input = await focusedSearchInput();

    fireEvent.change(input, { target: { value: 'first' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.change(input, { target: { value: 'second' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    await act(async () => {
      second.resolve(jsonResponse({ success: true, methods: [
        { project: 'order-core', methodHash: 'new', simpleClassName: 'NewService', methodName: 'submit' },
      ] }));
      await Promise.resolve();
    });
    expect(await screen.findByRole('option', { name: /NewService\.submit/ })).toBeInTheDocument();

    await act(async () => {
      first.resolve(jsonResponse({ success: true, methods: [
        { project: 'gateway', methodHash: 'old', simpleClassName: 'OldService', methodName: 'submit' },
      ] }));
      await Promise.resolve();
    });
    expect(screen.queryByRole('option', { name: /OldService\.submit/ })).not.toBeInTheDocument();
    expect(screen.getByRole('option', { name: /NewService\.submit/ })).toBeInTheDocument();
  });

  it('shares one real provider with AppLayout, performs one initialization request, and owns one main', async () => {
    const { fetchMock } = installFetchFixture();
    const { container } = renderWorkspace({ withLayout: true });

    expect(await screen.findByRole('main', { name: '搜索主工作区' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Gateway' })).toBeInTheDocument());
    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(container.querySelectorAll('[data-command-palette-instance]')).toHaveLength(1);
    expect(fetchMock.mock.calls.filter(([request]) => String(request) === '/api/methods')).toHaveLength(1);
  });

  it('does not steal slash focus while another modal is open', async () => {
    installFetchFixture();
    render(
      <WorkbenchDataProvider>
        <div role="dialog" aria-modal="true" aria-label="已有模态框" tabIndex={-1}>模态操作</div>
        <HomeWorkspace />
      </WorkbenchDataProvider>,
    );
    const input = await screen.findByRole('combobox', { name: '搜索方法、类、URI 或表' });
    const modalAction = screen.getByRole('dialog', { name: '已有模态框' });
    modalAction.focus();
    fireEvent.keyDown(window, { key: '/' });
    expect(modalAction).toHaveFocus();
    expect(input).not.toHaveFocus();
  });
});
