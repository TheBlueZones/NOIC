// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DashboardDetailsWorkspace } from '@/components/dashboard/DashboardDetailsWorkspace';

const push = vi.fn();
vi.mock('next/navigation', () => ({ useRouter: () => ({ push }) }));

describe('DashboardDetailsWorkspace', () => {
  beforeEach(() => {
    push.mockReset();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ success: true, type: 'methods', project: 'order-core', total: 30, limit: 20, offset: 0, items: [{ id: 'fixture-method', title: 'OrderService#submit', project: 'order-core', badge: 'internal', href: '/chain/fixture-order-create?project=order-core' }] }))));
  });

  it('keeps detail URL state on pagination and search', async () => {
    const user = userEvent.setup();
    render(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&project=order-core&limit=20&offset=0')} />);
    expect(await screen.findByRole('heading', { name: '方法' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '下一页' })).toHaveAttribute('href', expect.stringContaining('offset=20'));
    await user.type(screen.getByRole('searchbox', { name: '筛选详情' }), 'submit');
    await user.click(screen.getByRole('button', { name: '搜索详情' }));
    expect(push).toHaveBeenCalledWith(expect.stringContaining('q=submit'));
  });

  it('disables next-page navigation at the last page', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({
      success: true,
      type: 'methods',
      project: 'order-core',
      total: 30,
      limit: 20,
      offset: 20,
      items: [{ id: 'fixture-method', title: 'OrderService#submit', project: 'order-core' }],
    }))));

    render(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&project=order-core&limit=20&offset=20')} />);

    const nextPage = await screen.findByText('下一页');
    expect(nextPage).toHaveAttribute('aria-disabled', 'true');
    expect(nextPage).not.toHaveAttribute('href');
    expect(screen.queryByRole('link', { name: '下一页' })).not.toBeInTheDocument();
  });

  it('synchronizes a dirty search draft when browser history changes q', async () => {
    const user = userEvent.setup();
    const { rerender } = render(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&q=alpha')} />);
    await screen.findByText('OrderService#submit');
    const searchbox = screen.getByRole('searchbox', { name: '筛选详情' });

    await user.type(searchbox, '-local');
    expect(searchbox).toHaveValue('alpha-local');

    await act(async () => {
      rerender(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&q=beta')} />);
    });
    expect(screen.getByRole('searchbox', { name: '筛选详情' })).toHaveValue('beta');

    await act(async () => {
      rerender(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&q=alpha')} />);
    });
    expect(screen.getByRole('searchbox', { name: '筛选详情' })).toHaveValue('alpha');
  });

  it('normalizes invalid pagination parameters before fetching details', async () => {
    const invalidPaginationFetch = vi.fn().mockResolvedValue(new Response(JSON.stringify({
      success: true,
      type: 'methods',
      project: 'order-core',
      total: 0,
      limit: 100,
      offset: 0,
      items: [],
    })));
    vi.stubGlobal('fetch', invalidPaginationFetch);

    render(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&limit=invalid&offset=invalid')} />);

    await waitFor(() => expect(invalidPaginationFetch).toHaveBeenCalledWith('/api/dashboard/details?type=methods&limit=100&offset=0'));
  });

  it('keeps item selection and destination navigation as separate controls', async () => {
    render(<DashboardDetailsWorkspace searchParams={new URLSearchParams('type=methods&project=order-core')} />);

    const selectItem = await screen.findByRole('button', { name: /OrderService#submit/ });
    expect(selectItem.querySelector('a')).toBeNull();
    expect(screen.getByRole('link', { name: '打开 OrderService#submit' })).toHaveAttribute('href', '/chain/fixture-order-create?project=order-core');
  });
});
