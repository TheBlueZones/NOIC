// @vitest-environment jsdom

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import {
  EvidenceInspector,
  type EvidenceInspectorTab,
} from '../EvidenceInspector';

describe('EvidenceInspector', () => {
  it('can hide the collapse action without changing the inspector content', () => {
    render(
      <EvidenceInspector
        title="PaymentFacade#pay"
        activeTab="evidence"
        collapsed={false}
        showCollapseAction={false}
        onTabChange={vi.fn()}
        onCollapsedChange={vi.fn()}
        evidence={<p>证据内容</p>}
        details={<p>详情内容</p>}
        summary={<p>摘要内容</p>}
      />
    );

    expect(
      screen.queryByRole('button', { name: '收起证据检查器' })
    ).not.toBeInTheDocument();
  });

  it('renders one controlled tab panel and emits tab and collapse changes', async () => {
    const user = userEvent.setup();
    const onTabChange = vi.fn();
    const onCollapsedChange = vi.fn();
    const view = render(
      <EvidenceInspector
        title="PaymentFacade#pay"
        subtitle="gateway → payment"
        activeTab="evidence"
        collapsed={false}
        onTabChange={onTabChange}
        onCollapsedChange={onCollapsedChange}
        evidence={<p>evidence body</p>}
        details={<p>details body</p>}
        summary={<p>summary body</p>}
      />
    );

    const inspector = screen.getByRole('complementary', { name: '证据检查器' });
    const tabs = within(inspector).getAllByRole('tab');
    expect(tabs).toHaveLength(3);
    expect(within(inspector).getByRole('tablist')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: '证据' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getAllByRole('tabpanel')).toHaveLength(1);
    expect(screen.getByRole('tabpanel')).toHaveTextContent('evidence body');
    expect(screen.queryByText('details body')).not.toBeInTheDocument();
    expect(
      screen.getByRole('heading', { name: 'PaymentFacade#pay' })
    ).toBeInTheDocument();
    expect(screen.getByText('gateway → payment')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: '详情' }));
    expect(onTabChange).toHaveBeenCalledOnce();
    expect(onTabChange).toHaveBeenCalledWith('details');
    expect(screen.getByRole('tabpanel')).toHaveTextContent('evidence body');

    view.rerender(
      <EvidenceInspector
        title="PaymentFacade#pay"
        activeTab="details"
        collapsed={false}
        onTabChange={onTabChange}
        onCollapsedChange={onCollapsedChange}
        evidence={<p>evidence body</p>}
        details={<p>details body</p>}
        summary={<p>summary body</p>}
      />
    );
    expect(screen.getByRole('tab', { name: '详情' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getAllByRole('tabpanel')).toHaveLength(1);
    expect(screen.getByRole('tabpanel')).toHaveTextContent('details body');
    expect(screen.queryByText('evidence body')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '收起证据检查器' }));
    expect(onCollapsedChange).toHaveBeenCalledOnce();
    expect(onCollapsedChange).toHaveBeenCalledWith(true);
  });

  it('mounts only the expand action while collapsed', async () => {
    const user = userEvent.setup();
    const onCollapsedChange = vi.fn();
    render(
      <EvidenceInspector
        title="PaymentFacade#pay"
        activeTab="summary"
        collapsed
        onTabChange={vi.fn()}
        onCollapsedChange={onCollapsedChange}
        evidence={<p>evidence body</p>}
        details={<p>details body</p>}
        summary={<p>summary body</p>}
      />
    );

    const inspector = screen.getByRole('complementary', { name: '证据检查器' });
    expect(within(inspector).getAllByRole('button')).toHaveLength(1);
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    expect(screen.queryByRole('tabpanel')).not.toBeInTheDocument();
    expect(screen.queryByText('summary body')).not.toBeInTheDocument();
    expect(screen.queryByText('PaymentFacade#pay')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '展开证据检查器' }));
    expect(onCollapsedChange).toHaveBeenCalledOnce();
    expect(onCollapsedChange).toHaveBeenCalledWith(false);
  });

  it('uses arrow, Home, and End keys to move focus and activate tabs', async () => {
    const user = userEvent.setup();
    const onTabChange = vi.fn();

    function ControlledInspector() {
      const [activeTab, setActiveTab] =
        useState<EvidenceInspectorTab>('evidence');
      return (
        <EvidenceInspector
          title="PaymentFacade#pay"
          activeTab={activeTab}
          collapsed={false}
          onTabChange={(tab) => {
            onTabChange(tab);
            setActiveTab(tab);
          }}
          onCollapsedChange={vi.fn()}
          evidence={<p>evidence body</p>}
          details={<p>details body</p>}
          summary={<p>summary body</p>}
        />
      );
    }

    render(<ControlledInspector />);
    const evidenceTab = screen.getByRole('tab', { name: '证据' });
    const detailsTab = screen.getByRole('tab', { name: '详情' });
    const summaryTab = screen.getByRole('tab', { name: '摘要' });

    evidenceTab.focus();
    await user.keyboard('{ArrowRight}');
    expect(detailsTab).toHaveFocus();
    expect(detailsTab).toHaveAttribute('aria-selected', 'true');
    expect(detailsTab).toHaveAttribute('tabindex', '0');

    await user.keyboard('{End}');
    expect(summaryTab).toHaveFocus();
    expect(summaryTab).toHaveAttribute('aria-selected', 'true');

    await user.keyboard('{Home}');
    expect(evidenceTab).toHaveFocus();
    expect(evidenceTab).toHaveAttribute('aria-selected', 'true');

    await user.keyboard('{ArrowLeft}');
    expect(summaryTab).toHaveFocus();
    expect(summaryTab).toHaveAttribute('aria-selected', 'true');
    expect(onTabChange.mock.calls.map(([tab]) => tab)).toEqual([
      'details',
      'summary',
      'evidence',
      'summary',
    ]);
  });
});
