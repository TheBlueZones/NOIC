'use client';

import Link from 'next/link';
import { useRouter } from 'next/navigation';
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ChangeEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import { EmptyState } from '@/components/ui/EmptyState';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';
import { Panel } from '@/components/ui/Panel';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { useWorkbenchData } from '@/components/workbench/WorkbenchDataProvider';
import { useFavorites } from '@/hooks/useFavorites';
import { usePresets } from '@/hooks/usePresets';

interface SearchResult {
  project: string;
  methodHash: string;
  simpleClassName?: string;
  methodName?: string;
  className?: string;
  fullMethod?: string;
  showUri?: string | null;
  description?: string | null;
}

const HISTORY_KEY = 'search.history';
const HISTORY_LIMIT = 10;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function parseMethods(payload: unknown): SearchResult[] {
  if (!isRecord(payload) || !Array.isArray(payload.methods)) return [];
  return payload.methods.filter(
    (method): method is SearchResult =>
      isRecord(method) &&
      typeof method.project === 'string' &&
      typeof method.methodHash === 'string'
  );
}

function resultLabel(method: SearchResult) {
  return method.simpleClassName && method.methodName
    ? `${method.simpleClassName}.${method.methodName}`
    : method.fullMethod || method.methodName || method.methodHash;
}

function chainHref(method: SearchResult) {
  const params = new URLSearchParams({ project: method.project });
  if (method.showUri) params.set('uri', method.showUri);
  return `/chain/${encodeURIComponent(method.methodHash)}?${params}`;
}

function tableDestination(query: string) {
  const trimmed = query.trim();
  const fieldMatch = trimmed.match(/^tf:(.+)$/i);
  if (fieldMatch) {
    const term = fieldMatch[1].trim();
    return term ? `/tables?q=${encodeURIComponent(term)}` : null;
  }
  const tableMatch = trimmed.match(/^t:(.+)$/i);
  if (tableMatch) {
    const term = tableMatch[1].trim();
    return term ? `/tables?table=${encodeURIComponent(term)}` : null;
  }
  return null;
}

function isAbortError(error: unknown) {
  return error instanceof DOMException && error.name === 'AbortError';
}

function isEditable(target: EventTarget | null) {
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement ||
    (target instanceof HTMLElement && target.isContentEditable)
  );
}

export function HomeWorkspace() {
  const router = useRouter();
  const {
    projects,
    stats,
    loading: datasetLoading,
    error: datasetError,
  } = useWorkbenchData();
  const presetState = usePresets({
    prefKey: 'search',
    allProjectKeys: projects.map((project) => project.key),
  });
  const { favorites, isFavoritePending, removeFavorite } = useFavorites();
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<SearchResult[]>([]);
  const [searched, setSearched] = useState(false);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [favoriteError, setFavoriteError] = useState<string | null>(null);
  const [activeIndex, setActiveIndex] = useState(-1);
  const [recentSearches, setRecentSearches] = useState<string[]>([]);
  const recentSearchesRef = useRef<string[]>([]);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const requestIdRef = useRef(0);
  const historyWriteVersionRef = useRef(0);
  const historyWriteQueueRef = useRef<Promise<void>>(Promise.resolve());
  const datasetUnavailable =
    !datasetLoading && (projects.length === 0 || stats === null);
  const methodSearchReady =
    !datasetLoading && !datasetUnavailable && presetState.selectionHydrated;

  const invalidateSearch = useCallback(() => {
    requestIdRef.current += 1;
    abortRef.current?.abort();
    abortRef.current = null;
  }, []);

  const clearSearchState = useCallback(() => {
    invalidateSearch();
    setResults([]);
    setSearched(false);
    setSearching(false);
    setSearchError(null);
    setActiveIndex(-1);
  }, [invalidateSearch]);

  useEffect(() => () => invalidateSearch(), [invalidateSearch]);

  useEffect(() => {
    if (!document.querySelector('[aria-modal="true"]'))
      inputRef.current?.focus();
  }, []);

  useEffect(() => {
    const readVersion = historyWriteVersionRef.current;
    let cancelled = false;
    void fetch(`/api/preferences?key=${encodeURIComponent(HISTORY_KEY)}`)
      .then((response) => response.json())
      .then((payload: unknown) => {
        if (
          cancelled ||
          readVersion !== historyWriteVersionRef.current ||
          !isRecord(payload) ||
          payload.success !== true ||
          typeof payload.value !== 'string'
        )
          return;
        try {
          const parsed: unknown = JSON.parse(payload.value);
          if (Array.isArray(parsed)) {
            const next = parsed
              .filter((item): item is string => typeof item === 'string')
              .slice(0, HISTORY_LIMIT);
            recentSearchesRef.current = next;
            setRecentSearches(next);
          }
        } catch {
          // Optional history corruption must not block search.
        }
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const handleSlash = (event: KeyboardEvent) => {
      if (event.key !== '/' || event.metaKey || event.ctrlKey || event.altKey)
        return;
      if (
        document.querySelector('[aria-modal="true"]') ||
        isEditable(event.target)
      )
        return;
      event.preventDefault();
      inputRef.current?.focus();
    };
    window.addEventListener('keydown', handleSlash);
    return () => window.removeEventListener('keydown', handleSlash);
  }, []);

  const enqueueHistoryWrite = useCallback((snapshot: string[]) => {
    const write = async () => {
      try {
        await fetch('/api/preferences', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            key: HISTORY_KEY,
            value: JSON.stringify(snapshot),
          }),
        });
      } catch {
        // Optional history persistence must not block investigation work.
      }
    };
    historyWriteQueueRef.current = historyWriteQueueRef.current.then(
      write,
      write
    );
  }, []);

  const persistHistory = useCallback(
    (value: string) => {
      historyWriteVersionRef.current += 1;
      const next = [
        value,
        ...recentSearchesRef.current.filter((item) => item !== value),
      ].slice(0, HISTORY_LIMIT);
      recentSearchesRef.current = next;
      setRecentSearches(next);
      enqueueHistoryWrite(next);
    },
    [enqueueHistoryWrite]
  );

  const clearHistory = useCallback(() => {
    historyWriteVersionRef.current += 1;
    const next: string[] = [];
    recentSearchesRef.current = next;
    setRecentSearches(next);
    enqueueHistoryWrite(next);
  }, [enqueueHistoryWrite]);

  const openMethod = useCallback(
    (method: SearchResult) => {
      router.push(chainHref(method));
    },
    [router]
  );

  const performSearch = useCallback(
    async (override?: string) => {
      const trimmed = (override ?? query).trim();
      if (!trimmed) return;
      if (override !== undefined) setQuery(override);

      const tableHref = tableDestination(trimmed);
      if (tableHref) {
        clearSearchState();
        router.push(tableHref);
        return;
      }
      if (!methodSearchReady) {
        clearSearchState();
        inputRef.current?.focus();
        return;
      }

      persistHistory(trimmed);
      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      const requestId = requestIdRef.current + 1;
      requestIdRef.current = requestId;
      setSearching(true);
      setSearched(true);
      setSearchError(null);
      setResults([]);
      setActiveIndex(-1);

      const params = new URLSearchParams({ q: trimmed, limit: '50' });
      const projectsParam = presetState.getProjectsParam();
      if (projectsParam) params.set('projects', projectsParam);

      try {
        const response = await fetch(`/api/methods?${params}`, {
          signal: controller.signal,
        });
        if (!response.ok) throw new Error('方法搜索失败');
        const payload: unknown = await response.json();
        if (requestId !== requestIdRef.current || controller.signal.aborted)
          return;
        const next = parseMethods(payload);
        setResults(next);
        setActiveIndex(next.length > 0 ? 0 : -1);
      } catch (error) {
        if (requestId !== requestIdRef.current || isAbortError(error)) return;
        setSearchError(error instanceof Error ? error.message : '方法搜索失败');
        setResults([]);
        setActiveIndex(-1);
      } finally {
        if (requestId === requestIdRef.current) {
          setSearching(false);
          abortRef.current = null;
        }
      }
    },
    [
      clearSearchState,
      methodSearchReady,
      persistHistory,
      presetState,
      query,
      router,
    ]
  );

  const changeQuery = (event: ChangeEvent<HTMLInputElement>) => {
    if (searched || searching || searchError) clearSearchState();
    setQuery(event.target.value);
  };

  const handleSearchKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      clearSearchState();
      inputRef.current?.focus();
      return;
    }
    if (
      results.length > 0 &&
      (event.key === 'ArrowDown' || event.key === 'ArrowUp')
    ) {
      event.preventDefault();
      const step = event.key === 'ArrowDown' ? 1 : -1;
      setActiveIndex(
        (current) =>
          ((current < 0 ? 0 : current) + step + results.length) % results.length
      );
      return;
    }
    if (event.key !== 'Enter') return;
    event.preventDefault();
    if (searched && activeIndex >= 0 && results[activeIndex]) {
      openMethod(results[activeIndex]);
    } else {
      void performSearch();
    }
  };

  const changeProject = (change: () => void) => {
    if (!presetState.selectionHydrated) return;
    clearSearchState();
    change();
    inputRef.current?.focus();
  };

  const context = (
    <ContextSidebar
      title="调查上下文"
      description="限定项目范围，或从最近查询继续。"
    >
      <fieldset className="space-y-2">
        <legend className="mb-2 font-mono text-[11px] font-semibold uppercase tracking-[0.12em] text-[var(--text-muted)]">
          项目范围
        </legend>
        <button
          type="button"
          disabled={!presetState.selectionHydrated}
          aria-pressed={presetState.isAllSelected}
          onClick={() => changeProject(presetState.toggleAll)}
          className="w-full rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-3 py-2 text-left text-xs font-medium"
        >
          全部项目
        </button>
        {presetState.presets.map((preset) => (
          <button
            key={preset.id}
            type="button"
            disabled={!presetState.selectionHydrated}
            aria-label={`应用预设 ${preset.name}`}
            aria-pressed={presetState.matchingPreset(preset)}
            onClick={() => changeProject(() => presetState.applyPreset(preset))}
            className="w-full rounded-md border border-[var(--line)] px-3 py-2 text-left text-xs text-[var(--text-muted)]"
          >
            ★ {preset.name}
          </button>
        ))}
        {projects.map((project) => (
          <button
            key={project.key}
            type="button"
            disabled={!presetState.selectionHydrated}
            aria-label={project.label}
            aria-pressed={
              !presetState.isAllSelected &&
              presetState.selectedProjects.has(project.key)
            }
            onClick={() =>
              changeProject(() => presetState.toggleProject(project.key))
            }
            className="w-full rounded-md border border-[var(--line)] px-3 py-2 text-left text-xs text-[var(--text-muted)] aria-pressed:border-[var(--accent)] aria-pressed:bg-[var(--selection)] aria-pressed:text-[var(--text)]"
          >
            {project.label}
          </button>
        ))}
      </fieldset>

      <div className="my-4 h-px bg-[var(--line)]" />
      <section aria-labelledby="recent-searches-title">
        <div className="mb-2 flex items-center justify-between gap-2">
          <h3
            id="recent-searches-title"
            className="font-mono text-[11px] font-semibold uppercase tracking-[0.12em] text-[var(--text-muted)]"
          >
            最近查询
          </h3>
          {recentSearches.length > 0 ? (
            <button
              type="button"
              onClick={clearHistory}
              className="text-[11px] text-[var(--text-muted)]"
            >
              清空
            </button>
          ) : null}
        </div>
        {recentSearches.length > 0 ? (
          recentSearches.map((item) => (
            <button
              key={item}
              type="button"
              aria-label={`再次搜索 ${item}`}
              onClick={() => void performSearch(item)}
              className="block w-full truncate rounded-md px-2 py-1.5 text-left text-xs text-[var(--text-muted)] hover:bg-[var(--panel-raised)]"
            >
              {item}
            </button>
          ))
        ) : (
          <p className="text-xs leading-5 text-[var(--text-muted)]">
            完成搜索后会保留最近 10 条查询。
          </p>
        )}
      </section>
    </ContextSidebar>
  );

  const header = (
    <WorkspaceHeader
      eyebrow="Trace IDE · Investigation Entry"
      title="从方法开始调查"
      description="搜索方法、类名、URI，或用 t: / tf: 进入表分析。"
      metadata={
        stats ? (
          <Link
            href="/dashboard"
            aria-label={`查看数据概览，HTTP 接口 ${stats.controllers}，方法 ${stats.methods}，调用关系 ${stats.calls}`}
            className="rounded-md border border-[var(--line)] px-2 py-1 hover:bg-[var(--panel-raised)]"
          >
            查看数据概览 · {stats.controllers} 接口 / {stats.methods} 方法 /{' '}
            {stats.calls} 调用
          </Link>
        ) : undefined
      }
    />
  );

  return (
    <WorkbenchShell mainLabel="搜索主工作区" context={context} header={header}>
      <div className="mx-auto flex w-full max-w-5xl flex-col gap-4 p-5 sm:p-7">
        <Panel aria-labelledby="home-search-title" className="p-5 sm:p-6">
          <p className="mb-1 font-mono text-[11px] font-semibold uppercase tracking-[0.14em] text-[var(--accent)]">
            Search first
          </p>
          <h2
            id="home-search-title"
            className="text-xl font-semibold text-[var(--text)]"
          >
            定位一个方法，沿证据继续
          </h2>
          <p className="mt-1 text-sm text-[var(--text-muted)]">
            支持类名、方法名、HTTP URI；按 / 随时回到搜索。
          </p>
          <div className="mt-4 flex gap-2">
            <div className="min-w-0 flex-1">
              <label htmlFor="home-method-search" className="sr-only">
                搜索方法、类、URI 或表
              </label>
              <input
                ref={inputRef}
                id="home-method-search"
                type="search"
                role="combobox"
                aria-label="搜索方法、类、URI 或表"
                aria-autocomplete="list"
                aria-controls="home-search-results"
                aria-expanded={searched && results.length > 0}
                aria-activedescendant={
                  activeIndex >= 0
                    ? `home-search-result-${activeIndex}`
                    : undefined
                }
                value={query}
                onChange={changeQuery}
                onKeyDown={handleSearchKeyDown}
                placeholder="例如 OrderService#submit、/api/orders、t:t_order"
                className="h-11 w-full rounded-md border border-[var(--line-strong)] bg-[var(--canvas)] px-3 text-sm text-[var(--text)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--focus-ring)]"
              />
            </div>
            <button
              type="button"
              onClick={() => void performSearch()}
              disabled={
                searching ||
                !query.trim() ||
                (!tableDestination(query) && !methodSearchReady)
              }
              className="h-11 rounded-md bg-[var(--accent)] px-5 text-sm font-semibold text-[var(--accent-contrast)] disabled:opacity-50"
            >
              {searching ? '搜索中' : '搜索'}
            </button>
          </div>
          <p className="mt-3 text-xs text-[var(--text-muted)]">
            ↑↓ 选择，Enter 打开，Esc 退出；t: 打开表，tf: 搜索表结构。
          </p>
        </Panel>

        {datasetLoading ? (
          <LoadingState label="正在连接调用链数据" rows={3} />
        ) : null}
        {datasetUnavailable ? (
          <EmptyState
            title="尚未连接调用链数据"
            description={`请设置 DB_BASE_PATH 指向本机 JACG SQLite 数据目录，再重新启动应用。${datasetError ? ` 当前错误：${datasetError}` : ''}`}
            action={<Link href="/dashboard">查看数据集状态</Link>}
          />
        ) : null}
        {!datasetUnavailable && searchError ? (
          <ErrorState
            title="方法搜索失败"
            description={searchError}
            retryLabel="重试当前查询"
            onRetry={() => void performSearch()}
          />
        ) : null}
        {!datasetUnavailable && searching ? (
          <LoadingState label="正在搜索方法" rows={4} />
        ) : null}
        {!datasetUnavailable &&
        searched &&
        !searching &&
        !searchError &&
        results.length === 0 ? (
          <EmptyState
            title="未找到匹配的方法"
            description={`保留了查询“${query.trim()}”。可以去掉包名、参数或缩短关键词后重试。`}
            action={
              <button
                type="button"
                onClick={() => {
                  inputRef.current?.focus();
                  inputRef.current?.select();
                }}
              >
                精简搜索词
              </button>
            }
          />
        ) : null}

        {!datasetUnavailable && searched && !searching && results.length > 0 ? (
          <Panel aria-label="搜索结果" className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-[var(--line)] px-4 py-3">
              <h2 className="text-sm font-semibold text-[var(--text)]">
                方法结果
              </h2>
              <span className="text-xs text-[var(--text-muted)]">
                {results.length} 条
              </span>
            </div>
            <div
              id="home-search-results"
              role="listbox"
              aria-label="方法搜索结果"
            >
              {results.map((method, index) => (
                <button
                  key={`${method.project}:${method.methodHash}:${index}`}
                  id={`home-search-result-${index}`}
                  type="button"
                  role="option"
                  tabIndex={-1}
                  aria-selected={activeIndex === index}
                  onMouseEnter={() => setActiveIndex(index)}
                  onClick={() => openMethod(method)}
                  className="block w-full border-b border-[var(--line)] px-4 py-3 text-left last:border-b-0 aria-selected:bg-[var(--selection)]"
                >
                  <span className="flex items-start justify-between gap-4">
                    <span className="min-w-0">
                      <span className="block truncate text-sm font-semibold text-[var(--text)]">
                        {resultLabel(method)}
                      </span>
                      <span className="mt-1 block truncate font-mono text-xs text-[var(--text-muted)]">
                        {method.fullMethod ||
                          method.className ||
                          method.methodHash}
                      </span>
                    </span>
                    <span className="shrink-0 rounded border border-[var(--line)] px-2 py-1 text-[11px] text-[var(--text-muted)]">
                      {method.project}
                    </span>
                  </span>
                  {method.showUri || method.description ? (
                    <span className="mt-2 block text-xs text-[var(--text-muted)]">
                      {method.showUri || method.description}
                    </span>
                  ) : null}
                </button>
              ))}
            </div>
          </Panel>
        ) : null}

        {!datasetUnavailable && !searched && favorites.length > 0 ? (
          <Panel aria-labelledby="home-favorites-title" className="p-4">
            <div className="mb-3 flex items-center justify-between">
              <h2
                id="home-favorites-title"
                className="text-sm font-semibold text-[var(--text)]"
              >
                收藏调查
              </h2>
              <Link
                href="/favorites"
                className="text-xs text-[var(--text-muted)]"
              >
                查看全部
              </Link>
            </div>
            {favoriteError ? (
              <p role="alert" className="mb-3 text-sm text-[var(--risk)]">
                {favoriteError}
              </p>
            ) : null}
            <div className="grid gap-2 sm:grid-cols-2">
              {favorites.map((favorite) => (
                <div
                  key={favorite.id}
                  className="flex min-w-0 items-center gap-2 rounded-md border border-[var(--line)] bg-[var(--panel-raised)] p-3"
                >
                  <Link href={favorite.href} className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium text-[var(--text)]">
                      {favorite.title}
                    </span>
                    {favorite.subtitle ? (
                      <span className="mt-1 block truncate text-xs text-[var(--text-muted)]">
                        {favorite.subtitle}
                      </span>
                    ) : null}
                  </Link>
                  <button
                    type="button"
                    aria-label={`移除收藏 ${favorite.title}`}
                    disabled={isFavoritePending(favorite.id)}
                    onClick={() => {
                      setFavoriteError(null);
                      void removeFavorite(favorite.id).catch((reason) => {
                        setFavoriteError(
                          reason instanceof Error
                            ? reason.message
                            : '删除收藏失败'
                        );
                      });
                    }}
                    className="shrink-0 rounded px-2 py-1 text-xs text-[var(--text-muted)] disabled:opacity-50"
                  >
                    移除
                  </button>
                </div>
              ))}
            </div>
          </Panel>
        ) : null}
      </div>
    </WorkbenchShell>
  );
}
