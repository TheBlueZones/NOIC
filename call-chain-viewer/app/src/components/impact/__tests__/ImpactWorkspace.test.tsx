// @vitest-environment jsdom

import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ImpactWorkspace } from '@/components/impact/ImpactWorkspace';
import type { ImpactData } from '@/types/impact-workspace';

const data: ImpactData = {
  success: true,
  targets: [{ methodHash: 'fixture-target', simpleClassName: 'OrderService', methodName: 'submit', project: 'order-core' }],
  entries: [{
    entryType: 'http', methodHash: 'fixture-http', simpleClassName: 'OrderController',
    methodName: 'create', fullMethod: 'demo.OrderController:create()', showUri: 'POST /orders',
    path: ['OrderController#create', 'OrderService#submit'], project: 'gateway', confidence: 'confirmed',
  }],
  crossProjectEntries: [{
    entryType: 'dubbo', methodHash: 'fixture-dubbo', simpleClassName: 'PaymentFacade',
    methodName: 'pay', fullMethod: 'demo.PaymentFacade:pay()', showUri: 'PaymentFacade#pay',
    path: ['PaymentFacade#pay', 'OrderService#submit'], project: 'payment', crossProjectHop: 'payment -> order-core',
  }],
  potentialEntries: [{
    entryType: 'job', methodHash: 'fixture-job', simpleClassName: 'OrderRetryJob',
    methodName: 'execute', fullMethod: 'demo.OrderRetryJob:execute()', showUri: 'order-retry',
    path: ['OrderRetryJob#execute'], project: 'order-core', confidence: 'potential', reason: '仅存在候选反向路径',
  }],
  stats: { targetCount: 1, totalEntries: 3, httpCount: 1, dubboCount: 1, jobCount: 1, potentialCount: 1, projectsAffected: ['gateway', 'payment', 'order-core'] },
};

describe('ImpactWorkspace', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
  });

  it('groups confirmed and potential entries and synchronizes selected evidence', async () => {
    const user = userEvent.setup();
    const onMaxDepthChange = vi.fn();
    render(<ImpactWorkspace data={data} loading={false} error={null} maxDepth={15} onMaxDepthChange={onMaxDepthChange} onRetry={vi.fn()} />);

    expect(screen.getByRole('main', { name: '影响面主工作区' })).toBeInTheDocument();
    expect(screen.getByText('已确认入口')).toBeInTheDocument();
    expect(screen.getByText('候选入口')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /OrderController#create/ }));
    expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('POST /orders');
    expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('gateway');

    await user.selectOptions(screen.getByRole('combobox', { name: '分析深度' }), '20');
    expect(onMaxDepthChange).toHaveBeenCalledWith(20);
  });

  it('keeps the workbench visible and exposes retry on page failure', async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();
    render(<ImpactWorkspace data={null} loading={false} error="影响面请求失败" maxDepth={15} onMaxDepthChange={vi.fn()} onRetry={onRetry} />);

    expect(screen.getByRole('main', { name: '影响面主工作区' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '重试影响面分析' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('clears selected evidence when a fresh impact result replaces the current data', async () => {
    const user = userEvent.setup();
    const view = render(
      <ImpactWorkspace data={data} loading={false} error={null} maxDepth={15} onMaxDepthChange={vi.fn()} onRetry={vi.fn()} />,
    );
    await user.click(screen.getByRole('button', { name: /OrderController#create/ }));
    expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('POST /orders');

    view.rerender(
      <ImpactWorkspace
        data={{ ...data, entries: [] }}
        loading={false}
        error={null}
        maxDepth={15}
        onMaxDepthChange={vi.fn()}
        onRetry={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('选择一个入口'));
  });

  it('shows the cross-project hop for selected cross-project evidence', async () => {
    const user = userEvent.setup();
    render(<ImpactWorkspace data={data} loading={false} error={null} maxDepth={15} onMaxDepthChange={vi.fn()} onRetry={vi.fn()} />);

    await user.click(screen.getByRole('button', { name: /PaymentFacade#pay/ }));
    expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('payment -> order-core');
  });

  it('keeps selected evidence current when refreshed data retains the same key', async () => {
    const user = userEvent.setup();
    const view = render(<ImpactWorkspace data={data} loading={false} error={null} maxDepth={15} onMaxDepthChange={vi.fn()} onRetry={vi.fn()} />);

    await user.click(screen.getByRole('button', { name: /OrderController#create/ }));
    view.rerender(
      <ImpactWorkspace
        data={{
          ...data,
          entries: [{ ...data.entries[0], showUri: 'PATCH /orders' }],
        }}
        loading={false}
        error={null}
        maxDepth={15}
        onMaxDepthChange={vi.fn()}
        onRetry={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByRole('complementary', { name: '证据检查器' })).toHaveTextContent('PATCH /orders'));
  });
});
