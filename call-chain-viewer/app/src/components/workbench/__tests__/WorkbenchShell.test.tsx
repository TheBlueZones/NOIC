// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { AnchorHTMLAttributes, ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AppLayout } from '@/components/AppLayout';
import { ContextSidebar } from '../ContextSidebar';
import { WorkbenchShell } from '../WorkbenchShell';
import { WorkspaceHeader } from '../WorkspaceHeader';

const { pathnameState, useWorkbenchDataMock } = vi.hoisted(() => ({
  pathnameState: { value: '/chain/order' },
  useWorkbenchDataMock: vi.fn(),
}));

vi.mock('next/navigation', () => ({
  usePathname: () => pathnameState.value,
  useRouter: () => ({ push: vi.fn() }),
}));

vi.mock('next/link', () => ({
  default: ({
    href,
    children,
    ...props
  }: AnchorHTMLAttributes<HTMLAnchorElement> & {
    href: string;
    children: ReactNode;
  }) => (
    <a href={href} {...props}>
      {children}
    </a>
  ),
}));

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => useWorkbenchDataMock(),
}));

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  });
  act(() => window.dispatchEvent(new Event('resize')));
}

function renderShell(
  overrides: Partial<React.ComponentProps<typeof WorkbenchShell>> = {}
) {
  return render(
    <WorkbenchShell
      mainLabel="测试主工作区"
      context={<ContextSidebar title="调查上下文">上下文内容</ContextSidebar>}
      header={
        <WorkspaceHeader title="订单调用链" description="定位跨项目调用" />
      }
      inspector={<aside aria-label="测试证据检查器">检查器内容</aside>}
      {...overrides}
    >
      <p>主区内容</p>
    </WorkbenchShell>
  );
}

beforeEach(() => {
  setViewport(1440);
  pathnameState.value = '/chain/order';
  useWorkbenchDataMock.mockReset();
  useWorkbenchDataMock.mockReturnValue({
    projects: [{ key: 'gateway', label: 'Gateway' }],
    stats: { controllers: 1, methods: 2, calls: 3 },
    presets: [],
    loading: false,
    error: null,
    getPreference: vi.fn(() => null),
    setPreference: vi.fn().mockResolvedValue(undefined),
    savePresets: vi.fn().mockResolvedValue(undefined),
    refresh: vi.fn().mockResolvedValue(undefined),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('WorkbenchShell', () => {
  it('renders the locked regions in DOM order with exactly one named main landmark', () => {
    const { container } = renderShell();

    const context = screen.getByRole('complementary', { name: '调查上下文' });
    const header = screen.getByRole('banner');
    const main = screen.getByRole('main', { name: '测试主工作区' });
    const inspector = screen.getByRole('complementary', {
      name: '测试证据检查器',
    });

    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(main).toHaveTextContent('主区内容');
    expect(
      context.compareDocumentPosition(header) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();
    expect(
      header.compareDocumentPosition(main) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();
    expect(
      main.compareDocumentPosition(inspector) & Node.DOCUMENT_POSITION_FOLLOWING
    ).toBeTruthy();
    expect(
      container.querySelector('[data-workbench-region="inspector"]')
    ).not.toHaveAttribute('role', 'complementary');
  });

  it('keeps collapse props controlled and emits only explicit user changes', async () => {
    const user = userEvent.setup();
    const onContextCollapsedChange = vi.fn();
    const onInspectorCollapsedChange = vi.fn();
    const view = renderShell({
      onContextCollapsedChange,
      onInspectorCollapsedChange,
    });

    await user.click(screen.getByRole('button', { name: '收起调查上下文' }));
    await user.click(screen.getByRole('button', { name: '收起证据检查器' }));
    expect(onContextCollapsedChange).toHaveBeenCalledOnce();
    expect(onContextCollapsedChange).toHaveBeenCalledWith(true);
    expect(onInspectorCollapsedChange).toHaveBeenCalledOnce();
    expect(onInspectorCollapsedChange).toHaveBeenCalledWith(true);

    view.rerender(
      <WorkbenchShell
        mainLabel="测试主工作区"
        context={<ContextSidebar title="调查上下文">上下文内容</ContextSidebar>}
        inspector={<aside aria-label="测试证据检查器">检查器内容</aside>}
        contextCollapsed
        inspectorCollapsed
        onContextCollapsedChange={onContextCollapsedChange}
        onInspectorCollapsedChange={onInspectorCollapsedChange}
      >
        主区内容
      </WorkbenchShell>
    );

    await user.click(screen.getByRole('button', { name: '展开调查上下文' }));
    await user.click(screen.getByRole('button', { name: '展开证据检查器' }));
    expect(onContextCollapsedChange).toHaveBeenLastCalledWith(false);
    expect(onInspectorCollapsedChange).toHaveBeenLastCalledWith(false);
  });

  it('applies the 1180 and 1024 safety states without callbacks or preference writes', () => {
    const onContextCollapsedChange = vi.fn();
    const onInspectorCollapsedChange = vi.fn();
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const { container } = renderShell({
      contextCollapsed: false,
      inspectorCollapsed: false,
      onContextCollapsedChange,
      onInspectorCollapsedChange,
    });

    setViewport(1180);
    expect(container.firstElementChild).toHaveAttribute(
      'data-viewport-mode',
      'compact'
    );
    expect(screen.queryByText('上下文内容')).not.toBeInTheDocument();
    expect(screen.getByText('检查器内容')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '打开调查上下文' })
    ).toBeInTheDocument();

    setViewport(1024);
    expect(container.firstElementChild).toHaveAttribute(
      'data-viewport-mode',
      'overlay'
    );
    expect(screen.queryByText('上下文内容')).not.toBeInTheDocument();
    expect(screen.queryByText('检查器内容')).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '打开调查上下文' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '打开证据检查器' })
    ).toBeInTheDocument();

    expect(onContextCollapsedChange).not.toHaveBeenCalled();
    expect(onInspectorCollapsedChange).not.toHaveBeenCalled();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('opens closable overlays and drawers, dismisses with Escape, and restores trigger focus', async () => {
    const user = userEvent.setup();
    const onContextCollapsedChange = vi.fn();
    const onInspectorCollapsedChange = vi.fn();
    const { container } = renderShell({
      onContextCollapsedChange,
      onInspectorCollapsedChange,
    });

    setViewport(1024);
    const overlayTrigger = screen.getByRole('button', {
      name: '打开调查上下文',
    });
    overlayTrigger.focus();
    await user.click(overlayTrigger);
    expect(
      screen.getByRole('dialog', { name: '调查上下文覆盖层' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '关闭调查上下文' })
    ).toHaveFocus();
    expect(
      container.querySelector('[data-workbench-region="context"]')
    ).toHaveClass('z-50');
    expect(
      container.querySelector('[data-workbench-modal-backdrop]')
    ).toHaveClass('z-40');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(overlayTrigger).toHaveFocus());
    expect(screen.queryByText('上下文内容')).not.toBeInTheDocument();

    setViewport(820);
    expect(container.firstElementChild).toHaveAttribute(
      'data-viewport-mode',
      'drawer'
    );
    const drawerTrigger = screen.getByRole('button', {
      name: '打开证据检查器',
    });
    await user.click(drawerTrigger);
    expect(
      screen.getByRole('dialog', { name: '证据检查器抽屉' })
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '关闭证据检查器' }));
    await waitFor(() => expect(drawerTrigger).toHaveFocus());
    expect(screen.queryByText('检查器内容')).not.toBeInTheDocument();
    expect(onContextCollapsedChange).not.toHaveBeenCalled();
    expect(onInspectorCollapsedChange).not.toHaveBeenCalled();
  });

  it('traps focus inside a modal drawer and makes the workspace background inert', async () => {
    const user = userEvent.setup();
    setViewport(820);
    const { container } = render(
      <>
        <button type="button">工作台外部操作</button>
        <WorkbenchShell
          mainLabel="测试主工作区"
          context={
            <ContextSidebar title="调查上下文">
              <button type="button">上下文操作</button>
            </ContextSidebar>
          }
          header={<WorkspaceHeader title="订单调用链" />}
        >
          <button type="button">主区操作</button>
        </WorkbenchShell>
      </>
    );

    await user.click(screen.getByRole('button', { name: '打开调查上下文' }));
    const closeButton = screen.getByRole('button', { name: '关闭调查上下文' });
    const contextAction = screen.getByRole('button', { name: '上下文操作' });
    const main = container.querySelector('main');

    expect(closeButton).toHaveFocus();
    expect(main).toHaveAttribute('inert');
    expect(
      container.querySelector('[data-workbench-modal-backdrop]')
    ).toBeInTheDocument();

    await user.tab();
    expect(contextAction).toHaveFocus();
    await user.tab();
    expect(closeButton).toHaveFocus();
    await user.tab({ shift: true });
    expect(contextAction).toHaveFocus();
    expect(
      screen.getByRole('button', { name: '工作台外部操作' })
    ).not.toHaveFocus();
  });

  it('renders generic context and header content with unique accessible relationships', () => {
    render(
      <>
        <ContextSidebar title="项目筛选" description="选择待调查项目">
          筛选内容
        </ContextSidebar>
        <ContextSidebar title="章节" description="选择证据章节">
          章节内容
        </ContextSidebar>
        <WorkspaceHeader
          eyebrow="TRACE"
          title="调查标题"
          description="调查说明"
          metadata={<span>项目 gateway</span>}
          actions={<button type="button">收藏</button>}
        />
      </>
    );

    const sidebars = screen.getAllByRole('complementary');
    expect(sidebars[0]).toHaveAccessibleName('项目筛选');
    expect(sidebars[1]).toHaveAccessibleName('章节');
    expect(sidebars[0].getAttribute('aria-labelledby')).not.toBe(
      sidebars[1].getAttribute('aria-labelledby')
    );
    expect(
      screen.getByRole('heading', { level: 1, name: '调查标题' })
    ).toBeInTheDocument();
    expect(screen.getByText('TRACE')).toBeInTheDocument();
    expect(screen.getByText('项目 gateway')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '收藏' })).toBeInTheDocument();
  });

  it('lets AppLayout remain a non-landmark outlet around one page-owned shell', () => {
    const { container } = render(
      <AppLayout>
        <WorkbenchShell mainLabel="集成主工作区">页面内容</WorkbenchShell>
      </AppLayout>
    );

    const main = screen.getByRole('main', { name: '集成主工作区' });
    expect(screen.getAllByRole('main')).toHaveLength(1);
    expect(main.querySelector('main')).toBeNull();
    const outlet = container.querySelector('[data-scroll-container]');
    expect(outlet?.tagName).toBe('DIV');
    expect(outlet).toContainElement(main);
  });
});
