// @vitest-environment jsdom

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AnchorHTMLAttributes, ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppLayout } from '@/components/AppLayout';
import { CommandPalette, RECENT_INVESTIGATIONS_KEY } from '../CommandPalette';
import { GLOBAL_NAV_ITEMS } from '../NavigationRail';

const { pathnameState, routerPush, useWorkbenchDataMock } = vi.hoisted(() => ({
  pathnameState: { value: '/impact' },
  routerPush: vi.fn(),
  useWorkbenchDataMock: vi.fn(),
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

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => useWorkbenchDataMock(),
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function jsonResponse(methods: Array<Record<string, unknown>>) {
  return {
    ok: true,
    json: vi.fn().mockResolvedValue({ success: true, methods }),
  } as unknown as Response;
}

beforeEach(() => {
  pathnameState.value = '/impact';
  routerPush.mockReset();
  sessionStorage.clear();
  useWorkbenchDataMock.mockReset();
  useWorkbenchDataMock.mockReturnValue({
    projects: [],
    stats: null,
    presets: [],
    loading: false,
    error: null,
    getPreference: vi.fn(() => 'light'),
    setPreference: vi.fn().mockResolvedValue(undefined),
    savePresets: vi.fn().mockResolvedValue(undefined),
    refresh: vi.fn().mockResolvedValue(undefined),
  });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('CommandPalette', () => {
  it('opens globally, exposes every navigation action, closes with Escape, and restores focus', async () => {
    const user = userEvent.setup();
    render(
      <>
        <button type="button">原焦点</button>
        <CommandPalette />
      </>,
    );

    const originalFocus = screen.getByRole('button', { name: '原焦点' });
    originalFocus.focus();
    await user.keyboard('{Meta>}k{/Meta}');

    expect(screen.getAllByRole('dialog', { name: '全局命令面板' })).toHaveLength(1);
    expect(screen.getByRole('combobox', { name: '搜索命令、方法或表' })).toHaveFocus();
    for (const item of GLOBAL_NAV_ITEMS) {
      expect(screen.getByRole('option', { name: new RegExp(item.label) })).toHaveAttribute('data-href', item.href);
    }

    await user.keyboard('{Escape}');
    await waitFor(() => expect(originalFocus).toHaveFocus());
    expect(screen.queryByRole('dialog', { name: '全局命令面板' })).not.toBeInTheDocument();
  });

  it('mounts exactly one global instance in AppLayout and supports Ctrl+K off the home route', async () => {
    const user = userEvent.setup();
    const { container } = render(
      <AppLayout>
        <button type="button">页面操作</button>
      </AppLayout>,
    );

    const pageAction = screen.getByRole('button', { name: '页面操作' });
    pageAction.focus();
    await user.keyboard('{Control>}k{/Control}');

    expect(container.querySelectorAll('[data-command-palette-instance]')).toHaveLength(1);
    expect(screen.getAllByRole('dialog', { name: '全局命令面板' })).toHaveLength(1);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(pageAction).toHaveFocus());
  });

  it('does not open a second modal while the preset manager is active', async () => {
    const user = userEvent.setup();
    render(<AppLayout><p>页面</p></AppLayout>);

    await user.click(screen.getByRole('button', { name: '预设管理' }));
    expect(screen.getByText('预设列表')).toBeInTheDocument();
    await user.keyboard('{Meta>}k{/Meta}');

    expect(screen.queryByRole('dialog', { name: '全局命令面板' })).not.toBeInTheDocument();
  });

  it('uses arrow keys and Enter to navigate the active action', async () => {
    const user = userEvent.setup();
    render(<CommandPalette />);

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    await user.keyboard('{ArrowDown}{Enter}');

    expect(routerPush).toHaveBeenCalledWith('/dashboard');
    expect(screen.queryByRole('dialog', { name: '全局命令面板' })).not.toBeInTheDocument();
  });

  it('turns t: and tf: grammar into explicit table actions without method requests', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    render(<CommandPalette />);

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    const input = screen.getByRole('combobox', { name: '搜索命令、方法或表' });
    await user.type(input, 't:orders');
    const tableAction = screen.getByRole('option', { name: /打开表 orders/ });
    expect(tableAction).toHaveAttribute('data-href', '/tables?table=orders');
    await user.click(tableAction);
    expect(routerPush).toHaveBeenLastCalledWith('/tables?table=orders');

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    await user.type(screen.getByRole('combobox', { name: '搜索命令、方法或表' }), 'tf:order_id');
    const fieldAction = screen.getByRole('option', { name: /搜索表字段 order_id/ });
    expect(fieldAction).toHaveAttribute('data-href', '/tables?q=order_id');
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('debounces searches and prevents a late stale response from replacing newer results', async () => {
    vi.useFakeTimers();
    const first = deferred<Response>();
    const second = deferred<Response>();
    const fetchMock = vi.fn()
      .mockImplementationOnce(() => first.promise)
      .mockImplementationOnce(() => second.promise);
    vi.stubGlobal('fetch', fetchMock);
    render(<CommandPalette />);

    fireEvent.click(screen.getByRole('button', { name: '打开命令面板' }));
    const input = screen.getByRole('combobox', { name: '搜索命令、方法或表' });
    fireEvent.change(input, { target: { value: 'first' } });
    await act(async () => vi.advanceTimersByTime(150));
    expect(fetchMock).toHaveBeenLastCalledWith(
      '/api/methods?q=first&limit=20',
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );

    fireEvent.change(input, { target: { value: 'second' } });
    await act(async () => vi.advanceTimersByTime(150));
    expect(fetchMock).toHaveBeenLastCalledWith(
      '/api/methods?q=second&limit=20',
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );

    await act(async () => {
      second.resolve(jsonResponse([{ project: 'core', methodHash: 'second-hash', methodName: 'submit', simpleClassName: 'SecondService' }]));
      await Promise.resolve();
    });
    expect(screen.getByRole('option', { name: /SecondService\.submit/ })).toBeInTheDocument();

    await act(async () => {
      first.resolve(jsonResponse([{ project: 'core', methodHash: 'first-hash', methodName: 'submit', simpleClassName: 'FirstService' }]));
      await Promise.resolve();
    });
    expect(screen.queryByRole('option', { name: /FirstService\.submit/ })).not.toBeInTheDocument();
  });

  it('preserves the chain href contract and de-duplicates recent investigations at ten', async () => {
    const user = userEvent.setup();
    const methodHref = '/chain/hash%20value?project=core%20api&uri=%2Forders%2F%7Bid%7D%3Fq%3Dx';
    sessionStorage.setItem(RECENT_INVESTIGATIONS_KEY, JSON.stringify(Array.from({ length: 10 }, (_, index) => ({
      href: index === 5 ? methodHref : `/chain/history-${index}?project=core`,
      label: `History ${index}`,
      description: 'core',
    }))));
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(jsonResponse([{
      project: 'core api',
      methodHash: 'hash value',
      methodName: 'submit',
      simpleClassName: 'OrderService',
      showUri: '/orders/{id}?q=x',
    }])));
    render(<CommandPalette />);

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    await user.type(screen.getByRole('combobox', { name: '搜索命令、方法或表' }), 'submit');
    await user.click(await screen.findByRole('option', { name: /OrderService\.submit/ }));

    expect(routerPush).toHaveBeenCalledWith(methodHref);
    const stored = JSON.parse(sessionStorage.getItem(RECENT_INVESTIGATIONS_KEY) ?? '[]') as Array<{ href: string }>;
    expect(stored).toHaveLength(10);
    expect(stored[0]?.href).toBe(methodHref);
    expect(stored.filter((item) => item.href === methodHref)).toHaveLength(1);
  });

  it('still navigates when session storage rejects a recent investigation write', async () => {
    const user = userEvent.setup();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(jsonResponse([{
      project: 'core',
      methodHash: 'submit-hash',
      methodName: 'submit',
      simpleClassName: 'OrderService',
    }])));
    const storageWrite = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('Storage disabled', 'SecurityError');
    });
    render(<CommandPalette />);

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    await user.type(screen.getByRole('combobox', { name: '搜索命令、方法或表' }), 'submit');
    await user.click(await screen.findByRole('option', { name: /OrderService\.submit/ }));

    expect(routerPush).toHaveBeenCalledWith('/chain/submit-hash?project=core');
    storageWrite.mockRestore();
  });

  it('keeps navigation, recent investigations, and table grammar usable after a failed search', async () => {
    const user = userEvent.setup();
    sessionStorage.setItem(RECENT_INVESTIGATIONS_KEY, JSON.stringify([{
      href: '/chain/recent-hash?project=core',
      label: 'OrderService.submit',
      description: 'core',
    }]));
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false }));
    render(<CommandPalette />);

    await user.click(screen.getByRole('button', { name: '打开命令面板' }));
    await user.type(screen.getByRole('combobox', { name: '搜索命令、方法或表' }), 'broken');
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('方法搜索失败'));
    expect(screen.getByRole('option', { name: /影响面/ })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: /OrderService\.submit/ })).toBeInTheDocument();

    await user.clear(screen.getByRole('combobox', { name: '搜索命令、方法或表' }));
    await user.type(screen.getByRole('combobox', { name: '搜索命令、方法或表' }), 't:orders');
    expect(screen.getByRole('option', { name: /打开表 orders/ })).toBeInTheDocument();
  });
});
