'use client';

import { useMemo, useState } from 'react';
import Link from 'next/link';
import type { FavoriteItem } from '@/hooks/useFavorites';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import { EvidenceInspector } from '@/components/workbench/EvidenceInspector';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { EmptyState } from '@/components/ui/EmptyState';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';

type FavoriteFilter = '' | FavoriteItem['type'];

export interface FavoritesWorkspaceProps {
  favorites: FavoriteItem[];
  loaded: boolean;
  loadError: string | null;
  filter: FavoriteFilter;
  onFilterChange: (filter: FavoriteFilter) => void;
  onRemove: (id: string) => void | Promise<void>;
  reload: () => void;
}

const FILTERS: readonly { value: FavoriteFilter; label: string }[] = [
  { value: '', label: '全部' },
  { value: 'chain', label: '调用链' },
  { value: 'method', label: '方法' },
  { value: 'table', label: '表' },
  { value: 'impact', label: '影响面' },
];

const TYPE_LABEL: Record<FavoriteItem['type'], string> = {
  chain: '调用链',
  method: '方法',
  table: '表',
  impact: '影响面',
};

export function FavoritesWorkspace({
  favorites,
  loaded,
  loadError,
  filter,
  onFilterChange,
  onRemove,
  reload,
}: FavoritesWorkspaceProps) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [inspectorTab, setInspectorTab] = useState<
    'evidence' | 'details' | 'summary'
  >('evidence');
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const [removingId, setRemovingId] = useState<string | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const filtered = useMemo(
    () =>
      filter
        ? favorites.filter((favorite) => favorite.type === filter)
        : favorites,
    [favorites, filter]
  );
  const selected =
    filtered.find((favorite) => favorite.id === selectedId) ??
    filtered[0] ??
    null;
  const remove = async (id: string) => {
    if (removingId) return;
    setRemovingId(id);
    setRemoveError(null);
    try {
      await onRemove(id);
    } catch (reason) {
      setRemoveError(reason instanceof Error ? reason.message : '删除收藏失败');
    } finally {
      setRemovingId(null);
    }
  };

  return (
    <WorkbenchShell
      mainLabel="收藏主工作区"
      context={
        <ContextSidebar
          title="调查上下文"
          description="按类型筛选已保存的调查入口"
        >
          <div role="group" aria-label="收藏类型" className="grid gap-2">
            {FILTERS.map((item) => (
              <button
                key={item.value}
                type="button"
                aria-pressed={filter === item.value}
                onClick={() => onFilterChange(item.value)}
              >
                {item.label}
              </button>
            ))}
          </div>
        </ContextSidebar>
      }
      header={
        <WorkspaceHeader
          title="收藏"
          description={
            loadError
              ? '收藏数据暂不可用'
              : loaded
                ? `当前 ${filtered.length} 项`
                : '正在加载收藏'
          }
        />
      }
      inspector={
        <EvidenceInspector
          title={selected?.title ?? '未选择收藏'}
          activeTab={inspectorTab}
          collapsed={inspectorCollapsed}
          onTabChange={setInspectorTab}
          onCollapsedChange={setInspectorCollapsed}
          evidence={
            <dl>
              <dt>类型</dt>
              <dd>{selected ? TYPE_LABEL[selected.type] : '未提供'}</dd>
              <dt>副标题</dt>
              <dd>{selected?.subtitle ?? '未提供'}</dd>
            </dl>
          }
          details={
            <dl>
              <dt>目标</dt>
              <dd>{selected?.href ?? '未提供'}</dd>
              <dt>收藏时间</dt>
              <dd>
                {selected?.created_at
                  ? new Date(selected.created_at).toLocaleString()
                  : '未提供'}
              </dd>
            </dl>
          }
          summary={<p>当前页面不提供摘要</p>}
        />
      }
      inspectorCollapsed={inspectorCollapsed}
      onInspectorCollapsedChange={setInspectorCollapsed}
    >
      {removeError ? (
        <p role="alert" className="m-4 text-sm text-[var(--risk)]">
          {removeError}
        </p>
      ) : null}
      {loadError ? (
        <ErrorState
          title="收藏加载失败"
          description={loadError}
          onRetry={reload}
          retryLabel="重新加载"
        />
      ) : !loaded ? (
        <LoadingState label="正在加载收藏" />
      ) : filtered.length === 0 ? (
        <EmptyState
          title="没有匹配的收藏"
          description="可从搜索或调用链详情保存常用调查入口。"
          action={<Link href="/">回到搜索</Link>}
        />
      ) : (
        <ul aria-label="收藏列表" className="grid gap-2 p-4">
          {filtered.map((favorite) => (
            <li
              key={favorite.id}
              className="flex items-center gap-3 rounded-md border border-[var(--line)] p-3"
            >
              <button
                type="button"
                className="min-w-0 flex-1 text-left"
                aria-current={selected?.id === favorite.id ? 'true' : undefined}
                onClick={() => setSelectedId(favorite.id)}
              >
                <span className="block text-xs text-[var(--text-muted)]">
                  {TYPE_LABEL[favorite.type]}{' '}
                  {favorite.subtitle ? `· ${favorite.subtitle}` : ''}
                </span>
                <span className="block text-xs text-[var(--text-muted)]">
                  查看详情
                </span>
              </button>
              <Link
                href={favorite.href}
                className="min-w-0 flex-1 truncate font-mono text-sm text-[var(--accent)]"
              >
                {favorite.title}
              </Link>
              <button
                type="button"
                aria-label={`删除收藏 ${favorite.title}`}
                disabled={removingId === favorite.id}
                onClick={() => void remove(favorite.id)}
              >
                删除
              </button>
            </li>
          ))}
        </ul>
      )}
    </WorkbenchShell>
  );
}
