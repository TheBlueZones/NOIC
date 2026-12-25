'use client';

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import { createPortal } from 'react-dom';
import { useRouter } from 'next/navigation';
import { GLOBAL_NAV_ITEMS } from './NavigationRail';

export const RECENT_INVESTIGATIONS_KEY = 'trace-ide.recent-investigations';

interface MethodResult {
  project: string;
  methodHash: string;
  methodName?: string;
  simpleClassName?: string;
  fullMethod?: string;
  showUri?: string | null;
}

interface RecentInvestigation {
  href: string;
  label: string;
  description: string;
}

interface PaletteAction {
  id: string;
  kind: 'navigation' | 'recent' | 'table' | 'method';
  label: string;
  description: string;
  href: string;
}

const METHOD_SEARCH_DELAY_MS = 150;
const RECENT_INVESTIGATION_LIMIT = 10;

function navigationActions(): PaletteAction[] {
  return GLOBAL_NAV_ITEMS.map((item) => ({
    id: `navigation:${item.id}`,
    kind: 'navigation',
    label: item.label,
    description: item.href,
    href: item.href,
  }));
}

function readRecentInvestigations(): RecentInvestigation[] {
  try {
    const stored = JSON.parse(sessionStorage.getItem(RECENT_INVESTIGATIONS_KEY) ?? '[]');
    if (!Array.isArray(stored)) return [];
    return stored
      .filter((item): item is RecentInvestigation => (
        typeof item === 'object'
        && item !== null
        && typeof item.href === 'string'
        && item.href.startsWith('/chain/')
        && typeof item.label === 'string'
        && typeof item.description === 'string'
      ))
      .slice(0, RECENT_INVESTIGATION_LIMIT);
  } catch {
    return [];
  }
}

function writeRecentInvestigation(action: PaletteAction): RecentInvestigation[] {
  const next = [
    { href: action.href, label: action.label, description: action.description },
    ...readRecentInvestigations().filter((item) => item.href !== action.href),
  ].slice(0, RECENT_INVESTIGATION_LIMIT);
  try {
    sessionStorage.setItem(RECENT_INVESTIGATIONS_KEY, JSON.stringify(next));
  } catch {
    // Recent investigations are best-effort and must never block navigation.
  }
  return next;
}

function tableAction(query: string): PaletteAction | null {
  const trimmed = query.trim();
  const lowered = trimmed.toLowerCase();
  if (lowered.startsWith('tf:')) {
    const term = trimmed.slice(3).trim();
    if (!term) return null;
    return {
      id: `table-field:${term}`,
      kind: 'table',
      label: `搜索表字段 ${term}`,
      description: '在表结构中搜索字段或表名',
      href: `/tables?q=${encodeURIComponent(term)}`,
    };
  }
  if (lowered.startsWith('t:')) {
    const term = trimmed.slice(2).trim();
    if (!term) return null;
    return {
      id: `table:${term}`,
      kind: 'table',
      label: `打开表 ${term}`,
      description: '进入指定表的结构与血缘视图',
      href: `/tables?table=${encodeURIComponent(term)}`,
    };
  }
  return null;
}

function isTableGrammar(query: string) {
  const lowered = query.trimStart().toLowerCase();
  return lowered.startsWith('t:') || lowered.startsWith('tf:');
}

function methodAction(method: MethodResult): PaletteAction | null {
  if (!method.project || !method.methodHash) return null;
  const label = method.simpleClassName && method.methodName
    ? `${method.simpleClassName}.${method.methodName}`
    : method.fullMethod || method.methodName || method.methodHash;
  const uri = method.showUri
    ? `&uri=${encodeURIComponent(method.showUri)}`
    : '';
  return {
    id: `method:${method.project}:${method.methodHash}`,
    kind: 'method',
    label,
    description: method.showUri ? `${method.project} · ${method.showUri}` : method.project,
    href: `/chain/${encodeURIComponent(method.methodHash)}?project=${encodeURIComponent(method.project)}${uri}`,
  };
}

export function CommandPalette({ disabled = false }: { disabled?: boolean }) {
  const router = useRouter();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [methods, setMethods] = useState<MethodResult[]>([]);
  const [recentInvestigations, setRecentInvestigations] = useState<RecentInvestigation[]>([]);
  const [activeIndex, setActiveIndex] = useState(0);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const requestIdRef = useRef(0);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const abortRef = useRef<AbortController | null>(null);

  const invalidateSearch = useCallback(() => {
    requestIdRef.current += 1;
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = null;
    abortRef.current?.abort();
    abortRef.current = null;
  }, []);

  const closePalette = useCallback((restoreFocus = true) => {
    const opener = openerRef.current;
    invalidateSearch();
    setOpen(false);
    setSearching(false);
    openerRef.current = null;
    if (restoreFocus && opener) {
      queueMicrotask(() => {
        if (opener.isConnected) opener.focus();
      });
    }
  }, [invalidateSearch]);

  const openPalette = useCallback((opener: HTMLElement | null) => {
    if (disabled || document.querySelector('[aria-modal="true"]')) return;
    invalidateSearch();
    openerRef.current = opener;
    setQuery('');
    setMethods([]);
    setRecentInvestigations(readRecentInvestigations());
    setActiveIndex(0);
    setSearching(false);
    setSearchError(null);
    setOpen(true);
  }, [disabled, invalidateSearch]);

  useEffect(() => {
    const handleShortcut = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== 'k' || (!event.metaKey && !event.ctrlKey)) return;
      if (disabled || open || document.querySelector('[aria-modal="true"]')) return;
      event.preventDefault();
      openPalette(document.activeElement instanceof HTMLElement ? document.activeElement : null);
    };
    document.addEventListener('keydown', handleShortcut);
    return () => document.removeEventListener('keydown', handleShortcut);
  }, [disabled, open, openPalette]);

  useEffect(() => () => invalidateSearch(), [invalidateSearch]);

  useEffect(() => {
    if (!open) return;
    inputRef.current?.focus();

    const portal = document.querySelector<HTMLElement>('[data-command-palette-portal]');
    const background = Array.from(document.body.children)
      .filter((element): element is HTMLElement => element instanceof HTMLElement && element !== portal)
      .map((element) => ({
        element,
        inert: element.hasAttribute('inert'),
        ariaHidden: element.getAttribute('aria-hidden'),
      }));
    for (const entry of background) {
      entry.element.setAttribute('inert', '');
      entry.element.setAttribute('aria-hidden', 'true');
    }

    const handleModalKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closePalette();
        return;
      }
      if (event.key !== 'Tab') return;
      const dialog = dialogRef.current;
      if (!dialog) return;
      const focusable = Array.from(dialog.querySelectorAll<HTMLElement>(
        'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])',
      ));
      if (focusable.length === 0) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && (document.activeElement === first || !dialog.contains(document.activeElement))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (document.activeElement === last || !dialog.contains(document.activeElement))) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', handleModalKeyDown);

    return () => {
      document.removeEventListener('keydown', handleModalKeyDown);
      for (const entry of background) {
        if (!entry.inert) entry.element.removeAttribute('inert');
        if (entry.ariaHidden === null) entry.element.removeAttribute('aria-hidden');
        else entry.element.setAttribute('aria-hidden', entry.ariaHidden);
      }
    };
  }, [closePalette, open]);

  const scheduleSearch = (nextQuery: string) => {
    invalidateSearch();
    const requestId = requestIdRef.current;
    setMethods([]);
    setSearching(false);
    setSearchError(null);

    const trimmed = nextQuery.trim();
    if (!trimmed || isTableGrammar(trimmed)) return;

    timerRef.current = setTimeout(async () => {
      const controller = new AbortController();
      abortRef.current = controller;
      setSearching(true);
      try {
        const response = await fetch(
          `/api/methods?q=${encodeURIComponent(trimmed)}&limit=20`,
          { signal: controller.signal },
        );
        if (!response.ok) throw new Error('Method search request failed');
        const payload = await response.json() as { success?: boolean; methods?: unknown };
        if (payload.success !== true || !Array.isArray(payload.methods)) {
          throw new Error('Invalid method search response');
        }
        if (requestId !== requestIdRef.current || controller.signal.aborted) return;
        setMethods(payload.methods as MethodResult[]);
      } catch {
        if (requestId !== requestIdRef.current || controller.signal.aborted) return;
        setMethods([]);
        setSearchError('方法搜索失败，导航与最近调查仍可使用');
      } finally {
        if (requestId === requestIdRef.current && !controller.signal.aborted) {
          setSearching(false);
        }
      }
    }, METHOD_SEARCH_DELAY_MS);
  };

  const handleQueryChange = (event: ChangeEvent<HTMLInputElement>) => {
    const nextQuery = event.target.value;
    setQuery(nextQuery);
    setActiveIndex(0);
    scheduleSearch(nextQuery);
  };

  const actions = useMemo(() => {
    const table = tableAction(query);
    const recent: PaletteAction[] = recentInvestigations.map((item) => ({
      id: `recent:${item.href}`,
      kind: 'recent',
      label: item.label,
      description: `最近调查 · ${item.description}`,
      href: item.href,
    }));
    const methodActions = methods
      .map(methodAction)
      .filter((action): action is PaletteAction => action !== null);
    return [
      ...(table ? [table] : []),
      ...navigationActions(),
      ...recent,
      ...methodActions,
    ];
  }, [methods, query, recentInvestigations]);

  const navigate = (action: PaletteAction) => {
    if (action.kind === 'method') {
      setRecentInvestigations(writeRecentInvestigation(action));
    }
    closePalette(false);
    router.push(action.href);
  };

  const handleInputKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActiveIndex((index) => (index + 1) % actions.length);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((index) => (index - 1 + actions.length) % actions.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const action = actions[activeIndex];
      if (action) navigate(action);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      closePalette();
    }
  };

  return (
    <div data-command-palette-instance>
      <button
        type="button"
        aria-label="打开命令面板"
        title="打开命令面板（⌘/Ctrl + K）"
        disabled={disabled}
        onClick={(event) => openPalette(event.currentTarget)}
        className="sidebar-btn-hover inline-flex h-10 w-10 items-center justify-center rounded-md text-[var(--sidebar-text-muted)] transition-colors disabled:cursor-not-allowed disabled:opacity-45"
      >
        <svg aria-hidden="true" className="h-5 w-5" fill="none" viewBox="0 0 24 24" strokeWidth={1.6} stroke="currentColor">
          <path strokeLinecap="round" strokeLinejoin="round" d="M5 5h14v14H5zM8 9h8m-8 4h5" />
        </svg>
      </button>

      {open && typeof document !== 'undefined' ? createPortal(
        <div data-command-palette-portal className="fixed inset-0 z-[100] flex items-start justify-center px-4 pt-[min(16vh,140px)]">
          <div
            aria-hidden="true"
            className="absolute inset-0 bg-black/55 backdrop-blur-[2px]"
            onMouseDown={() => closePalette()}
          />
          <div
            ref={dialogRef}
            role="dialog"
            aria-modal="true"
            aria-label="全局命令面板"
            className="relative flex max-h-[70vh] w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-[var(--line-strong)] bg-[var(--panel)] text-[var(--text)] shadow-2xl"
          >
            <div className="flex items-center gap-2 border-b border-[var(--line)] p-3">
              <input
                ref={inputRef}
                role="combobox"
                aria-label="搜索命令、方法或表"
                aria-controls="command-palette-results"
                aria-expanded="true"
                aria-autocomplete="list"
                aria-activedescendant={actions[activeIndex] ? `command-palette-option-${activeIndex}` : undefined}
                value={query}
                onChange={handleQueryChange}
                onKeyDown={handleInputKeyDown}
                placeholder="搜索方法，或输入 t:表名 / tf:字段"
                className="min-w-0 flex-1 bg-transparent px-2 py-2 text-sm outline-none placeholder:text-[var(--text-subtle)]"
              />
              <button
                type="button"
                aria-label="关闭命令面板"
                onClick={() => closePalette()}
                className="rounded-md border border-[var(--line)] px-2 py-1 text-xs text-[var(--text-muted)]"
              >
                Esc
              </button>
            </div>

            {(searching || searchError) ? (
              <div role="status" className="border-b border-[var(--line)] px-4 py-2 text-xs text-[var(--text-muted)]">
                {searching ? '正在搜索方法…' : searchError}
              </div>
            ) : null}

            <div id="command-palette-results" role="listbox" aria-label="命令结果" className="min-h-0 overflow-y-auto p-2">
              {actions.map((action, index) => (
                <button
                  id={`command-palette-option-${index}`}
                  key={action.id}
                  type="button"
                  role="option"
                  aria-selected={index === activeIndex}
                  data-href={action.href}
                  tabIndex={-1}
                  onMouseEnter={() => setActiveIndex(index)}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => navigate(action)}
                  className="flex w-full items-center justify-between gap-4 rounded-md px-3 py-2 text-left text-sm aria-selected:bg-[var(--accent-soft)]"
                >
                  <span className="min-w-0 truncate font-medium">{action.label}</span>
                  <span className="shrink-0 truncate text-xs text-[var(--text-subtle)]">{action.description}</span>
                </button>
              ))}
            </div>
          </div>
        </div>,
        document.body,
      ) : null}
    </div>
  );
}
