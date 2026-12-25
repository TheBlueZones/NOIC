// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AnchorHTMLAttributes, ReactNode } from 'react';
import { hydrateRoot } from 'react-dom/client';
import { renderToString } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppLayout } from '@/components/AppLayout';
import { GLOBAL_NAV_ITEMS, NavigationRail } from '../NavigationRail';

const { pathnameState, useWorkbenchDataMock } = vi.hoisted(() => ({
  pathnameState: { value: '/dashboard/details' },
  useWorkbenchDataMock: vi.fn(),
}));

vi.mock('next/navigation', () => ({
  usePathname: () => pathnameState.value,
  useRouter: () => ({ push: vi.fn() }),
}));

vi.mock('next/link', () => ({
  default: ({ href, children, ...props }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; children: ReactNode }) => (
    <a href={href} {...props}>{children}</a>
  ),
}));

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => useWorkbenchDataMock(),
}));

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  act(() => window.dispatchEvent(new Event('resize')));
}

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  setViewport(1440);
  pathnameState.value = '/dashboard/details';
  document.documentElement.classList.remove('dark');
  useWorkbenchDataMock.mockReset();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('NavigationRail', () => {
  it('exports one stable six-route navigation contract', () => {
    expect(GLOBAL_NAV_ITEMS.map(({ id, label, href }) => ({ id, label, href }))).toEqual([
      { id: 'search', label: '搜索', href: '/' },
      { id: 'dashboard', label: '大盘', href: '/dashboard' },
      { id: 'tables', label: '表结构', href: '/tables' },
      { id: 'impact', label: '影响面', href: '/impact' },
      { id: 'favorites', label: '收藏', href: '/favorites' },
      { id: 'prompts', label: '提示词', href: '/prompts' },
    ]);
  });

  it('renders one desktop navigation with accessible labels and one current route', () => {
    render(<NavigationRail utilities={<button type="button">全局工具</button>} />);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    expect(screen.getAllByRole('navigation', { name: '主导航' })).toHaveLength(1);
    expect(nav).toHaveAttribute('data-layout', 'rail');
    for (const item of GLOBAL_NAV_ITEMS) {
      expect(screen.getByRole('link', { name: item.label })).toHaveAttribute('href', item.href);
    }
    expect(nav.querySelectorAll('[aria-current="page"]')).toHaveLength(1);
    expect(screen.getByRole('link', { name: '大盘' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('button', { name: '全局工具' })).toBeInTheDocument();
  });

  it('does not let the root item overmatch another route', () => {
    pathnameState.value = '/impact';
    render(<NavigationRail />);

    expect(screen.getByRole('link', { name: '影响面' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: '搜索' })).not.toHaveAttribute('aria-current');
  });

  it('changes the same navigation into a top toolbar below 960px with the same actions', () => {
    const { container } = render(
      <NavigationRail
        utilities={(
          <>
            <button type="button">打开命令面板</button>
            <button type="button">预设管理</button>
          </>
        )}
      />,
    );

    setViewport(959);
    const nav = screen.getByRole('navigation', { name: '主导航' });
    expect(nav).toHaveAttribute('data-layout', 'top-toolbar');
    expect(screen.getAllByRole('navigation', { name: '主导航' })).toHaveLength(1);
    expect(screen.getAllByRole('link')).toHaveLength(GLOBAL_NAV_ITEMS.length);
    expect(screen.getByRole('button', { name: '打开命令面板' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '预设管理' })).toBeInTheDocument();

    setViewport(960);
    expect(container.querySelector('nav')).toHaveAttribute('data-layout', 'rail');
  });

  it('uses provider-owned theme, projects, and presets without duplicate GET requests', async () => {
    const user = userEvent.setup();
    const setPreference = vi.fn().mockResolvedValue(undefined);
    const savePresets = vi.fn().mockResolvedValue(undefined);
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    useWorkbenchDataMock.mockReturnValue({
      projects: [{ key: 'gateway', label: 'Gateway' }],
      stats: { controllers: 1, methods: 2, calls: 3 },
      presets: [{ id: 'core', name: 'Core', projects: ['gateway'] }],
      loading: false,
      error: null,
      getPreference: (key: string) => key === 'ui.theme' ? 'dark' : null,
      setPreference,
      savePresets,
      refresh: vi.fn().mockResolvedValue(undefined),
    });

    render(<AppLayout><p>页面</p></AppLayout>);

    await waitFor(() => expect(document.documentElement).toHaveClass('dark'));
    expect(fetchMock).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: '打开命令面板' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '切换亮色模式' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '切换亮色模式' }));
    expect(setPreference).toHaveBeenCalledWith('ui.theme', 'light');
    expect(document.documentElement).not.toHaveClass('dark');

    await user.click(screen.getByRole('button', { name: '预设管理' }));
    expect(screen.getByText('预设列表')).toBeInTheDocument();
    expect(screen.getByText(/Core/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /gateway/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '保存全部' }));
    expect(savePresets).toHaveBeenCalledWith([{ id: 'core', name: 'Core', projects: ['gateway'] }]);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('keeps the preset modal and draft after a failed save, then closes after a successful retry', async () => {
    const user = userEvent.setup();
    const firstSave = deferred<void>();
    const savePresets = vi
      .fn()
      .mockReturnValueOnce(firstSave.promise)
      .mockResolvedValueOnce(undefined);
    useWorkbenchDataMock.mockReturnValue({
      projects: [{ key: 'gateway', label: 'Gateway' }],
      stats: null,
      presets: [{ id: 'core', name: 'Core', projects: ['gateway'] }],
      loading: false,
      error: null,
      getPreference: vi.fn(() => 'light'),
      setPreference: vi.fn().mockResolvedValue(undefined),
      savePresets,
      refresh: vi.fn().mockResolvedValue(undefined),
    });

    render(<AppLayout><p>页面</p></AppLayout>);
    await user.click(screen.getByRole('button', { name: '预设管理' }));
    const nameInput = screen.getByRole('textbox');
    await user.clear(nameInput);
    await user.type(nameInput, 'Core 草稿');
    const saveButton = screen.getByRole('button', { name: '保存全部' });
    await user.click(saveButton);

    expect(saveButton).toBeDisabled();
    await user.click(saveButton);
    expect(savePresets).toHaveBeenCalledTimes(1);

    await act(async () => {
      firstSave.reject(new Error('偏好写入失败'));
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('偏好写入失败');
    expect(screen.getByRole('dialog', { name: '预设管理' })).toBeInTheDocument();
    expect(nameInput).toHaveValue('Core 草稿');

    await user.click(screen.getByRole('button', { name: '保存全部' }));
    await waitFor(() => {
      expect(savePresets).toHaveBeenCalledTimes(2);
      expect(
        screen.queryByRole('dialog', { name: '预设管理' })
      ).not.toBeInTheDocument();
    });
    expect(savePresets).toHaveBeenLastCalledWith([
      { id: 'core', name: 'Core 草稿', projects: ['gateway'] },
    ]);
  });

  it('hydrates deterministically when the system theme is dark and no preference exists', async () => {
    useWorkbenchDataMock.mockReturnValue({
      projects: [],
      stats: null,
      presets: [],
      loading: false,
      error: null,
      getPreference: vi.fn(() => null),
      setPreference: vi.fn().mockResolvedValue(undefined),
      savePresets: vi.fn().mockResolvedValue(undefined),
      refresh: vi.fn().mockResolvedValue(undefined),
    });

    const browserWindow = window;
    vi.stubGlobal('window', undefined);
    const serverHtml = renderToString(<AppLayout><p>页面</p></AppLayout>);
    vi.stubGlobal('window', browserWindow);
    vi.stubGlobal('matchMedia', vi.fn());
    Object.defineProperty(browserWindow, 'matchMedia', {
      configurable: true,
      value: vi.fn(() => ({
        matches: true,
        media: '(prefers-color-scheme: dark)',
        onchange: null,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        addListener: vi.fn(),
        removeListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
    });

    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const container = document.createElement('div');
    container.innerHTML = serverHtml;
    document.body.appendChild(container);

    const root = hydrateRoot(container, <AppLayout><p>页面</p></AppLayout>);
    try {
      await act(async () => undefined);
      expect(consoleError.mock.calls.flat().join(' ')).not.toMatch(/hydration|did not match/i);
      await waitFor(() => expect(document.documentElement).toHaveClass('dark'));
    } finally {
      await act(async () => root.unmount());
      container.remove();
      consoleError.mockRestore();
    }
  });

  it('keeps command, preset, prompt, and theme controls in the mobile toolbar', () => {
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
    setViewport(820);

    render(<AppLayout><p>页面</p></AppLayout>);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    expect(nav).toHaveAttribute('data-layout', 'top-toolbar');
    expect(screen.getByRole('button', { name: '打开命令面板' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '预设管理' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '常用提示词' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '切换暗色模式' })).toBeInTheDocument();
  });
});
