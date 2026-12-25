// 方法搜索组件 - 基于 java-all-call-graph 数据

'use client';

import { useState, useCallback, useRef, useEffect } from 'react';
import { useRouter } from 'next/navigation';
import { extractParams } from '@/lib/format';
import { buildFavoriteId } from '@/lib/favorite-id';
import { useFavorites } from '@/hooks/useFavorites';

interface MethodResult {
  project: string;
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  className: string;
  fullMethod: string;
  returnType: string | null;
  showUri?: string;
  annotationName?: string;
  action?: string | null;
  description?: string | null;
  entryType?: 'http' | 'dubbo' | 'job' | null;
}

interface MethodSearchProps {
  onSelect?: (method: MethodResult) => void;
  placeholder?: string;
  showActions?: boolean;
  projectFilter?: string | string[];
}

export function buildChainHref(
  method: Pick<MethodResult, 'methodHash' | 'project' | 'showUri'>
) {
  const params = new URLSearchParams({ project: method.project });
  if (method.showUri) params.set('uri', method.showUri);
  return `/chain/${encodeURIComponent(method.methodHash)}?${params}`;
}

export function MethodSearch({
  onSelect,
  placeholder = '搜索方法 (类名#方法名 或 URI)',
  showActions = true,
  projectFilter,
}: MethodSearchProps) {
  const router = useRouter();
  const projectFilterValues =
    projectFilter === undefined
      ? null
      : Array.isArray(projectFilter)
        ? projectFilter
        : projectFilter
            .split(',')
            .map((project) => project.trim())
            .filter(Boolean);
  const projectFilterKey = projectFilterValues
    ? JSON.stringify(projectFilterValues)
    : '*';
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<MethodResult[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedIndex, setSelectedIndex] = useState(-1);
  const {
    loaded: favoritesLoaded,
    isFavorited,
    isFavoritePending,
    toggleFavorite,
  } = useFavorites();
  const debounceTimerRef = useRef<NodeJS.Timeout | null>(null);
  const searchSequenceRef = useRef(0);
  const queryRef = useRef('');
  const listRef = useRef<HTMLUListElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const visibleResults = projectFilterValues
    ? results.filter((method) => projectFilterValues.includes(method.project))
    : results;

  useEffect(() => {
    return () => {
      searchSequenceRef.current += 1;
      if (debounceTimerRef.current) {
        clearTimeout(debounceTimerRef.current);
      }
    };
  }, []);

  const search = useCallback(
    async (searchQuery: string, sequence: number) => {
      if (sequence !== searchSequenceRef.current) return;

      if (!searchQuery.trim()) {
        setResults([]);
        setSelectedIndex(-1);
        setError(null);
        setLoading(false);
        return;
      }

      setLoading(true);
      setError(null);

      try {
        const params = new URLSearchParams({ limit: '20' });
        if (searchQuery.trim()) {
          params.set('q', searchQuery);
        }
        if (projectFilterKey !== '*') {
          const scopedProjects = JSON.parse(projectFilterKey) as string[];
          params.set('projects', scopedProjects.join(','));
        }

        const res = await fetch(`/api/methods?${params}`);
        const data = await res.json();

        if (sequence !== searchSequenceRef.current) return;
        if (!res.ok) {
          throw new Error(data.error || 'Search failed');
        }

        setResults(data.methods || []);
        setSelectedIndex(-1);
      } catch (e) {
        if (sequence !== searchSequenceRef.current) return;
        setError(e instanceof Error ? e.message : 'Search failed');
        setResults([]);
      } finally {
        if (sequence === searchSequenceRef.current) setLoading(false);
      }
    },
    [projectFilterKey]
  );

  useEffect(() => {
    const sequence = searchSequenceRef.current + 1;
    searchSequenceRef.current = sequence;
    if (debounceTimerRef.current) {
      clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = null;
    }
    setSelectedIndex(-1);
    void search(queryRef.current, sequence);
  }, [projectFilterKey, search]);

  const handleInputChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const value = e.target.value;
    const sequence = searchSequenceRef.current + 1;
    searchSequenceRef.current = sequence;
    queryRef.current = value;
    setQuery(value);

    if (debounceTimerRef.current) {
      clearTimeout(debounceTimerRef.current);
    }

    debounceTimerRef.current = setTimeout(() => {
      search(value, sequence);
    }, 300);
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (visibleResults.length === 0) return;

    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault();
        setSelectedIndex((prev) => {
          const next = prev < visibleResults.length - 1 ? prev + 1 : 0;
          scrollToItem(next);
          return next;
        });
        break;
      case 'ArrowUp':
        e.preventDefault();
        setSelectedIndex((prev) => {
          const next = prev > 0 ? prev - 1 : visibleResults.length - 1;
          scrollToItem(next);
          return next;
        });
        break;
      case 'Enter':
        e.preventDefault();
        if (selectedIndex >= 0 && selectedIndex < visibleResults.length) {
          handleSelect(visibleResults[selectedIndex]);
        }
        break;
      case 'Escape':
        setResults([]);
        setSelectedIndex(-1);
        break;
    }
  };

  const scrollToItem = (index: number) => {
    const list = listRef.current;
    if (!list) return;
    const item = list.children[index] as HTMLElement;
    if (item) {
      item.scrollIntoView({ block: 'nearest' });
    }
  };

  const handleSelect = (method: MethodResult) => {
    onSelect?.(method);
    const nextQuery = `${method.simpleClassName}#${method.methodName}`;
    queryRef.current = nextQuery;
    setQuery(nextQuery);
    setResults([]);
  };

  const handleViewChain = (method: MethodResult, e: React.MouseEvent) => {
    e.stopPropagation();
    router.push(buildChainHref(method));
    setResults([]);
  };

  const handleImpact = (method: MethodResult, e: React.MouseEvent) => {
    e.stopPropagation();
    router.push(
      `/impact?methodHash=${encodeURIComponent(method.methodHash)}&project=${encodeURIComponent(method.project)}`
    );
    setResults([]);
  };

  return (
    <div className="relative w-full">
      <div className="relative">
        <input
          ref={inputRef}
          type="text"
          value={query}
          onChange={handleInputChange}
          onKeyDown={handleKeyDown}
          placeholder={placeholder}
          className="w-full px-4 py-2.5 rounded-xl text-sm focus:outline-none focus:ring-2 transition-all"
          style={{
            background: 'var(--background)',
            border: '1px solid var(--border)',
            color: 'var(--foreground)',
          }}
          role="combobox"
          aria-expanded={visibleResults.length > 0}
          aria-activedescendant={
            selectedIndex >= 0 ? `search-result-${selectedIndex}` : undefined
          }
          aria-autocomplete="list"
          aria-controls="search-results-list"
        />
        {loading && (
          <div className="absolute right-3 top-1/2 -translate-y-1/2">
            <div className="w-4 h-4 border-2 border-blue-500 border-t-transparent rounded-full animate-spin" />
          </div>
        )}
      </div>

      {error && (
        <div className="mt-2 text-sm text-red-600 dark:text-red-400">
          {error}
        </div>
      )}

      {visibleResults.length > 0 && (
        <ul
          ref={listRef}
          id="search-results-list"
          role="listbox"
          className="absolute z-10 w-full mt-1 rounded-xl shadow-lg max-h-96 overflow-auto"
          style={{
            background: 'var(--card)',
            border: '1px solid var(--border)',
          }}
        >
          {visibleResults.map((method, index) => (
            <li
              key={`${method.project}-${method.methodHash}`}
              id={`search-result-${index}`}
              role="option"
              aria-selected={index === selectedIndex}
              style={{ borderBottom: '1px solid var(--border)' }}
              className="last:border-b-0"
            >
              <div
                className="px-4 py-2.5 transition-colors"
                style={{
                  background:
                    index === selectedIndex
                      ? 'var(--card-hover)'
                      : 'transparent',
                }}
                onMouseEnter={(e) => {
                  setSelectedIndex(index);
                  e.currentTarget.style.background = 'var(--card-hover)';
                }}
                onMouseLeave={(e) => {
                  if (index !== selectedIndex) {
                    e.currentTarget.style.background = 'transparent';
                  }
                }}
              >
                <button
                  type="button"
                  onClick={() => handleSelect(method)}
                  className="w-full text-left"
                >
                  <div className="flex items-center justify-between">
                    <span
                      className="font-mono text-sm"
                      style={{ color: 'var(--foreground)' }}
                    >
                      <span
                        className="inline-flex items-center px-1.5 py-0.5 rounded-md text-xs font-medium mr-1.5"
                        style={{
                          background: 'var(--card-hover)',
                          color: 'var(--muted)',
                        }}
                      >
                        {method.project}
                      </span>
                      {method.entryType === 'http' && (
                        <span className="inline-flex items-center px-1.5 py-0.5 rounded-md text-xs font-medium mr-1.5 bg-emerald-100 text-emerald-700 dark:bg-emerald-900/30 dark:text-emerald-400">
                          HTTP
                        </span>
                      )}
                      {method.entryType === 'dubbo' && (
                        <span className="inline-flex items-center px-1.5 py-0.5 rounded-md text-xs font-medium mr-1.5 bg-purple-100 text-purple-700 dark:bg-purple-900/30 dark:text-purple-400">
                          Dubbo
                        </span>
                      )}
                      {method.entryType === 'job' && (
                        <span className="inline-flex items-center px-1.5 py-0.5 rounded-md text-xs font-medium mr-1.5 bg-amber-100 text-amber-700 dark:bg-amber-900/30 dark:text-amber-400">
                          Job
                        </span>
                      )}
                      {method.simpleClassName}#{method.methodName}
                      <span style={{ color: 'var(--muted-foreground)' }}>
                        {extractParams(method.fullMethod)}
                      </span>
                    </span>
                    {method.showUri && (
                      <span className="px-2 py-0.5 text-xs bg-emerald-50 dark:bg-emerald-900/20 text-emerald-700 dark:text-emerald-400 rounded-md">
                        {method.annotationName?.includes('Get')
                          ? 'GET'
                          : 'POST'}
                      </span>
                    )}
                  </div>
                  {method.showUri && (
                    <div className="text-sm font-mono text-blue-600 dark:text-blue-400 mt-0.5">
                      {method.showUri}
                    </div>
                  )}
                  <div
                    className="text-xs truncate mt-0.5"
                    style={{ color: 'var(--muted)' }}
                  >
                    {method.className}
                  </div>
                </button>

                {showActions && (
                  <div className="flex gap-2 mt-2">
                    <button
                      type="button"
                      onClick={(e) => handleViewChain(method, e)}
                      className="px-2 py-1 text-xs rounded-md transition-colors font-medium"
                      style={{
                        background: 'var(--accent-light)',
                        color: 'var(--accent)',
                      }}
                    >
                      查看调用链
                    </button>
                    <button
                      type="button"
                      onClick={(e) => handleImpact(method, e)}
                      className="px-2 py-1 text-xs rounded-md transition-colors font-medium bg-purple-50 dark:bg-purple-900/20 text-purple-600 dark:text-purple-400"
                    >
                      影响面
                    </button>
                    <button
                      type="button"
                      disabled={
                        !favoritesLoaded ||
                        isFavoritePending(
                          buildFavoriteId(
                            'method',
                            method.methodHash,
                            method.project
                          )
                        )
                      }
                      aria-busy={
                        isFavoritePending(
                          buildFavoriteId(
                            'method',
                            method.methodHash,
                            method.project
                          )
                        ) ||
                        undefined
                      }
                      onClick={(e) => {
                        e.stopPropagation();
                        const favId = buildFavoriteId(
                          'method',
                          method.methodHash,
                          method.project
                        );
                        void Promise.resolve(
                          toggleFavorite({
                            id: favId,
                            type: 'method',
                            title: `${method.simpleClassName}#${method.methodName}`,
                            subtitle: method.showUri || method.project,
                            href: buildChainHref(method),
                          })
                        ).catch((reason) => {
                          setError(
                            reason instanceof Error
                              ? reason.message
                              : '收藏操作失败'
                          );
                        });
                      }}
                      className="px-2 py-1 text-xs rounded-md transition-colors font-medium disabled:opacity-50"
                      style={{
                        color: isFavorited(
                          buildFavoriteId(
                            'method',
                            method.methodHash,
                            method.project
                          )
                        )
                          ? '#f59e0b'
                          : 'var(--muted)',
                      }}
                    >
                      {isFavorited(
                        buildFavoriteId(
                          'method',
                          method.methodHash,
                          method.project
                        )
                      )
                        ? '★ 已收藏'
                        : '☆ 收藏'}
                    </button>
                  </div>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
