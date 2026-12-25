// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { FavoritesWorkspace } from '@/components/favorites/FavoritesWorkspace';
import type { FavoriteItem } from '@/hooks/useFavorites';

const favorites: FavoriteItem[] = [
  {
    id: 'fav-chain',
    type: 'chain',
    title: 'OrderController#create',
    subtitle: 'gateway',
    href: '/chain/fixture-order-create?project=gateway',
    created_at: 1,
  },
  {
    id: 'fav-table',
    type: 'table',
    title: 't_order',
    subtitle: 'order-core',
    href: '/tables?table=t_order',
    created_at: 2,
  },
];

describe('FavoritesWorkspace', () => {
  it('preserves favorite hrefs and removes items through the controlled callback', async () => {
    const user = userEvent.setup();
    const onRemove = vi.fn();
    render(
      <FavoritesWorkspace
        favorites={favorites}
        loaded
        loadError={null}
        filter=""
        onFilterChange={vi.fn()}
        onRemove={onRemove}
        reload={vi.fn()}
      />
    );

    expect(
      screen.getByRole('main', { name: '收藏主工作区' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('link', { name: /OrderController#create/ })
    ).toHaveAttribute('href', favorites[0].href);
    await user.click(
      screen.getByRole('button', { name: '删除收藏 OrderController#create' })
    );
    expect(onRemove).toHaveBeenCalledWith('fav-chain');
  });

  it('announces a failed deletion instead of silently losing the error', async () => {
    const user = userEvent.setup();
    const onRemove = vi.fn().mockRejectedValue(new Error('删除服务不可用'));
    render(
      <FavoritesWorkspace
        favorites={favorites}
        loaded
        loadError={null}
        filter=""
        onFilterChange={vi.fn()}
        onRemove={onRemove}
        reload={vi.fn()}
      />
    );

    await user.click(
      screen.getByRole('button', { name: '删除收藏 OrderController#create' })
    );

    expect(await screen.findByRole('alert')).toHaveTextContent(
      '删除服务不可用'
    );
  });

  it('shows a load error instead of an empty state and retries on request', async () => {
    const user = userEvent.setup();
    const reload = vi.fn();
    render(
      <FavoritesWorkspace
        favorites={[]}
        loaded={false}
        loadError="加载收藏失败：HTTP 500"
        filter=""
        onFilterChange={vi.fn()}
        onRemove={vi.fn()}
        reload={reload}
      />
    );

    expect(
      screen.getByRole('heading', { name: '收藏加载失败' })
    ).toBeInTheDocument();
    expect(screen.getByText('加载收藏失败：HTTP 500')).toBeInTheDocument();
    expect(screen.getByText('收藏数据暂不可用')).toBeInTheDocument();
    expect(screen.queryByText('当前 0 项')).not.toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { name: '没有匹配的收藏' })
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '重新加载' }));
    expect(reload).toHaveBeenCalledOnce();
  });
});
