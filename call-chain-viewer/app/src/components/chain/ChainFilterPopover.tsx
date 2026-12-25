'use client';

import {
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';
import { useAnchoredPortalPosition } from './ChainCommandBar';
import { readChainViewportWidth } from './ChainStage';

export interface ChainFilterPopoverProps {
  query: string;
  includeTags: ReadonlySet<string>;
  excludeTags: ReadonlySet<string>;
  keyNodeOnly: boolean;
  keyNodeTags: ReadonlySet<string>;
  availableTags: readonly string[];
  currentMatchIndex: number;
  matchCount: number;
  onQueryChange: (value: string) => void;
  onIncludeTagsChange: (tags: ReadonlySet<string>) => void;
  onExcludeTagsChange: (tags: ReadonlySet<string>) => void;
  onKeyNodeOnlyChange: (value: boolean) => void;
  onKeyNodeTagsChange: (tags: ReadonlySet<string>) => void;
  onClearActiveFilters: () => void;
  onExpandAll: () => void;
  onCollapseAll: () => void;
  onNextMatch: () => void;
  onPreviousMatch: () => void;
}

export type ChainFilterPresentation = 'popover' | 'drawer';

export function resolveChainFilterPresentation(
  viewportWidth: number
): ChainFilterPresentation {
  return viewportWidth < 960 ? 'drawer' : 'popover';
}

interface BackgroundSnapshot {
  root: HTMLElement;
  inert: boolean;
  ariaHidden: string | null;
}

function copyWithToggle(values: ReadonlySet<string>, value: string) {
  const next = new Set(values);
  if (next.has(value)) next.delete(value);
  else next.add(value);
  return next;
}

export function ChainFilterPopover(props: ChainFilterPopoverProps) {
  const [open, setOpen] = useState(false);
  const [viewportWidth, setViewportWidth] = useState(() =>
    readChainViewportWidth()
  );
  const panelId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const sectionRef = useRef<HTMLElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const drawerRef = useRef<HTMLDivElement>(null);
  const drawerCloseRef = useRef<HTMLButtonElement>(null);
  const clearButtonRef = useRef<HTMLButtonElement>(null);
  const backgroundSnapshotRef = useRef<BackgroundSnapshot | null>(null);
  const wasOpenRef = useRef(false);
  const presentation = resolveChainFilterPresentation(viewportWidth);
  const popoverPosition = useAnchoredPortalPosition(
    open && presentation === 'popover',
    triggerRef,
    popoverRef,
    'start'
  );

  const restoreBackground = () => {
    const snapshot = backgroundSnapshotRef.current;
    if (!snapshot) return;
    snapshot.root.inert = snapshot.inert;
    if (snapshot.ariaHidden === null) {
      snapshot.root.removeAttribute('aria-hidden');
    } else {
      snapshot.root.setAttribute('aria-hidden', snapshot.ariaHidden);
    }
    backgroundSnapshotRef.current = null;
  };

  useEffect(() => {
    const measure = () => setViewportWidth(readChainViewportWidth());
    measure();
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  }, []);

  useEffect(() => {
    if (!open || presentation !== 'drawer') return;

    const root = triggerRef.current?.closest<HTMLElement>(
      '[data-chain-workbench]'
    );
    if (root) {
      backgroundSnapshotRef.current = {
        root,
        inert: Boolean(root.inert),
        ariaHidden: root.getAttribute('aria-hidden'),
      };
      root.inert = true;
      root.setAttribute('aria-hidden', 'true');
    }

    drawerCloseRef.current?.focus();

    return () => {
      restoreBackground();
    };
  }, [open, presentation]);

  useEffect(() => {
    if (!open) return;
    if (presentation === 'popover') searchRef.current?.focus();
  }, [open, presentation]);

  useEffect(() => {
    if (wasOpenRef.current && !open) triggerRef.current?.focus();
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    if (!open || presentation !== 'popover') return;
    const closeOnOutsideClick = (event: MouseEvent) => {
      if (
        !sectionRef.current?.contains(event.target as Node) &&
        !popoverRef.current?.contains(event.target as Node)
      )
        setOpen(false);
    };
    document.addEventListener('mousedown', closeOnOutsideClick);
    return () => document.removeEventListener('mousedown', closeOnOutsideClick);
  }, [open, presentation]);

  const close = () => setOpen(false);
  const removeTag = (
    values: ReadonlySet<string>,
    value: string,
    onChange: (next: ReadonlySet<string>) => void
  ) => {
    const next = new Set(values);
    next.delete(value);
    onChange(next);
  };

  const activeFilterButtons = (
    <>
      {props.query ? (
        <button
          type="button"
          aria-label={`移除搜索 ${props.query}`}
          onClick={() => props.onQueryChange('')}
        >
          搜索：{props.query}
        </button>
      ) : null}
      {[...props.includeTags].map((tag) => (
        <button
          key={`include:${tag}`}
          type="button"
          aria-label={`移除包含 ${tag}`}
          onClick={() =>
            removeTag(props.includeTags, tag, props.onIncludeTagsChange)
          }
        >
          包含：{tag}
        </button>
      ))}
      {[...props.excludeTags].map((tag) => (
        <button
          key={`exclude:${tag}`}
          type="button"
          aria-label={`移除排除 ${tag}`}
          onClick={() =>
            removeTag(props.excludeTags, tag, props.onExcludeTagsChange)
          }
        >
          排除：{tag}
        </button>
      ))}
      {props.keyNodeOnly ? (
        <button
          type="button"
          aria-label="移除仅关键节点"
          onClick={() => props.onKeyNodeOnlyChange(false)}
        >
          仅关键节点
        </button>
      ) : null}
    </>
  );

  const clearAll = () => {
    props.onClearActiveFilters();
  };

  const filterControls = (
    <div className="grid gap-3 p-3">
      <div className="flex flex-wrap items-center gap-2">
        <input
          ref={searchRef}
          aria-label="链内搜索"
          role="searchbox"
          value={props.query}
          onChange={(event) => props.onQueryChange(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== 'Enter') return;
            event.preventDefault();
            if (event.shiftKey) props.onPreviousMatch();
            else props.onNextMatch();
          }}
          className="min-h-8 rounded border border-[var(--border)] bg-transparent px-2 text-sm"
          placeholder="搜索调用链"
        />
        <span className="text-xs text-[var(--muted)]">
          {props.matchCount
            ? `${props.currentMatchIndex + 1}/${props.matchCount}`
            : '0/0'}
        </span>
        <button type="button" aria-label="上一个匹配" onClick={props.onPreviousMatch}>
          上一个匹配
        </button>
        <button type="button" aria-label="下一个匹配" onClick={props.onNextMatch}>
          下一个匹配
        </button>
      </div>

      <button
        type="button"
        onClick={() => props.onKeyNodeOnlyChange(!props.keyNodeOnly)}
        aria-pressed={props.keyNodeOnly}
      >
        仅关键节点
      </button>

      <div className="grid gap-2">
        {props.availableTags.map((tag) => {
          const included = props.includeTags.has(tag);
          const excluded = props.excludeTags.has(tag);
          return (
            <div key={tag} className="flex flex-wrap items-center gap-2 text-xs">
              <label>
                <input
                  type="checkbox"
                  aria-label={`包含 ${tag}`}
                  checked={included}
                  disabled={excluded}
                  onChange={() =>
                    props.onIncludeTagsChange(
                      copyWithToggle(props.includeTags, tag)
                    )
                  }
                />
                包含
              </label>
              <label>
                <input
                  type="checkbox"
                  aria-label={`排除 ${tag}`}
                  checked={excluded}
                  disabled={included}
                  onChange={() =>
                    props.onExcludeTagsChange(
                      copyWithToggle(props.excludeTags, tag)
                    )
                  }
                />
                排除
              </label>
              <label>
                <input
                  type="checkbox"
                  aria-label={`关键节点 ${tag}`}
                  checked={props.keyNodeTags.has(tag)}
                  onChange={() =>
                    props.onKeyNodeTagsChange(
                      copyWithToggle(props.keyNodeTags, tag)
                    )
                  }
                />
                关键
              </label>
            </div>
          );
        })}
      </div>

      {[...props.includeTags].some((tag) => props.excludeTags.has(tag)) ? (
        <span className="text-xs text-[var(--danger)]">
          同一标签不能同时包含和排除
        </span>
      ) : null}

      <div className="flex flex-wrap gap-2">
        <button type="button" onClick={props.onExpandAll}>
          展开全部
        </button>
        <button type="button" onClick={props.onCollapseAll}>
          折叠全部
        </button>
        <button
          ref={clearButtonRef}
          type="button"
          onClick={clearAll}
          onKeyDown={(event) => {
            if (
              presentation === 'drawer' &&
              event.key === 'Tab' &&
              !event.shiftKey
            ) {
              event.preventDefault();
              drawerCloseRef.current?.focus();
            }
          }}
        >
          清除全部筛选
        </button>
      </div>
    </div>
  );

  const drawerSurface = (
    <div
      ref={drawerRef}
      id={panelId}
      data-chain-workbench
      data-chain-filter-backdrop
      role="dialog"
      aria-modal="true"
      aria-label="调用链筛选"
      className="chain-filter-backdrop fixed inset-0 z-50 flex justify-end bg-black/35"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          event.preventDefault();
          close();
        }
      }}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault();
          close();
        }
      }}
    >
      <div className="chain-filter-popover chain-filter-drawer h-full bg-[var(--background)]">
        <div className="flex justify-end p-3">
          <button
            ref={drawerCloseRef}
            type="button"
            aria-label="关闭筛选"
            onClick={close}
            onKeyDown={(event) => {
              if (event.key === 'Tab' && event.shiftKey) {
                event.preventDefault();
                clearButtonRef.current?.focus();
              }
            }}
          >
            关闭筛选
          </button>
        </div>
        {filterControls}
      </div>
    </div>
  );

  return (
    <section
      ref={sectionRef}
      aria-label="调用链筛选控制"
      className="relative flex flex-wrap items-center gap-2"
    >
      <button
        ref={triggerRef}
        type="button"
        aria-label="筛选调用链"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen((current) => !current)}
      >
        筛选
      </button>
      <div aria-label="生效筛选条件" className="flex flex-wrap gap-2">
        {activeFilterButtons}
      </div>
      {open &&
      presentation === 'popover' &&
      typeof document !== 'undefined'
        ? createPortal(
            <div
              ref={popoverRef}
              id={panelId}
              data-chain-workbench
              role="dialog"
              aria-label="调用链筛选"
              className="chain-filter-popover fixed z-40 w-[min(20rem,calc(100vw-16px))] overflow-y-auto rounded border border-[var(--border)] bg-[var(--background)]"
              style={popoverPosition}
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  event.preventDefault();
                  close();
                }
              }}
            >
              {filterControls}
            </div>,
            document.body
          )
        : null}
      {open && presentation === 'drawer' && typeof document !== 'undefined'
        ? createPortal(drawerSurface, document.body)
        : null}
    </section>
  );
}
