'use client';

import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import { ChainViewSwitch } from '@/components/chain/ChainViewSwitch';
import type { ChainSplitView, ChainView } from '@/lib/chain-url-state';

type AnchoredPortalAlignment = 'start' | 'end';

const PORTAL_MARGIN = 8;
const PORTAL_GAP = 8;

export function useAnchoredPortalPosition<
  TTrigger extends HTMLElement,
  TSurface extends HTMLElement,
>(
  open: boolean,
  triggerRef: RefObject<TTrigger | null>,
  surfaceRef: RefObject<TSurface | null>,
  alignment: AnchoredPortalAlignment
): CSSProperties {
  const [position, setPosition] = useState<CSSProperties>({
    visibility: 'hidden',
  });

  useLayoutEffect(() => {
    if (!open) return undefined;

    const updatePosition = () => {
      const trigger = triggerRef.current;
      const surface = surfaceRef.current;
      if (!trigger || !surface) return;

      const triggerBox = trigger.getBoundingClientRect();
      const surfaceWidth = Math.min(
        surface.offsetWidth,
        window.innerWidth - PORTAL_MARGIN * 2
      );
      const surfaceHeight = surface.offsetHeight;
      const preferredLeft =
        alignment === 'end'
          ? triggerBox.right - surfaceWidth
          : triggerBox.left;
      const left = Math.max(
        PORTAL_MARGIN,
        Math.min(
          preferredLeft,
          window.innerWidth - surfaceWidth - PORTAL_MARGIN
        )
      );
      const belowTop = triggerBox.bottom + PORTAL_GAP;
      const availableBelow = window.innerHeight - belowTop - PORTAL_MARGIN;
      const availableAbove = triggerBox.top - PORTAL_GAP - PORTAL_MARGIN;
      const openAbove = surfaceHeight > availableBelow && availableAbove > availableBelow;
      const maxHeight = Math.max(0, openAbove ? availableAbove : availableBelow);
      const top = openAbove
        ? Math.max(
            PORTAL_MARGIN,
            triggerBox.top - PORTAL_GAP - Math.min(surfaceHeight, maxHeight)
          )
        : belowTop;

      setPosition({
        top,
        left,
        maxHeight,
        visibility: 'visible',
      });
    };

    updatePosition();
    window.addEventListener('resize', updatePosition);
    window.addEventListener('scroll', updatePosition, true);
    return () => {
      window.removeEventListener('resize', updatePosition);
      window.removeEventListener('scroll', updatePosition, true);
    };
  }, [alignment, open, surfaceRef, triggerRef]);

  return position;
}

export interface ChainCommandBarProps {
  title: string;
  description?: string;
  project?: string;
  uri?: string;
  entryType: string;
  methodHash?: string;
  view: ChainView;
  split?: ChainSplitView | undefined;
  evidencePinned: boolean;
  evidenceButtonRef: RefObject<HTMLButtonElement | null>;
  moreButtonRef: RefObject<HTMLButtonElement | null>;
  favoritePressed: boolean;
  favoritePending: boolean;
  favoriteReady: boolean;
  summaryPending: boolean;
  filters: ReactNode;
  onViewChange: (view: ChainView) => void;
  onSplitChange?: (split: ChainSplitView | undefined) => void;
  onOpenEvidence: () => void;
  onToggleFavorite: () => void;
  onGenerateSummary: () => void;
  onViewYaml: () => void;
  onCopyLink: () => void;
  onCopyYaml: () => void;
  onDownloadYaml: () => void;
}

export function ChainCommandBar({
  title,
  description,
  project,
  uri,
  entryType,
  methodHash,
  view,
  split,
  evidencePinned,
  evidenceButtonRef,
  moreButtonRef,
  favoritePressed,
  favoritePending,
  favoriteReady,
  summaryPending,
  filters,
  onViewChange,
  onSplitChange,
  onOpenEvidence,
  onToggleFavorite,
  onGenerateSummary,
  onViewYaml,
  onCopyLink,
  onCopyYaml,
  onDownloadYaml,
}: ChainCommandBarProps) {
  const [moreOpen, setMoreOpen] = useState(false);
  const moreMenuId = useId();
  const moreRootRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const firstMenuItemRef = useRef<HTMLButtonElement>(null);
  const restoreMoreFocusRef = useRef(true);
  const wasMoreOpenRef = useRef(false);
  const moreMenuPosition = useAnchoredPortalPosition(
    moreOpen,
    moreButtonRef,
    moreMenuRef,
    'end'
  );

  useEffect(() => {
    if (moreOpen) firstMenuItemRef.current?.focus();
  }, [moreOpen]);

  useEffect(() => {
    if (wasMoreOpenRef.current && !moreOpen && restoreMoreFocusRef.current) {
      moreButtonRef.current?.focus();
    }
    if (!moreOpen) restoreMoreFocusRef.current = true;
    wasMoreOpenRef.current = moreOpen;
  }, [moreButtonRef, moreOpen]);

  useEffect(() => {
    if (!moreOpen) return;
    const closeOnOutsideClick = (event: MouseEvent) => {
      if (
        moreRootRef.current?.contains(event.target as Node) ||
        moreMenuRef.current?.contains(event.target as Node)
      )
        return;
      restoreMoreFocusRef.current = true;
      setMoreOpen(false);
    };
    document.addEventListener('mousedown', closeOnOutsideClick);
    return () => document.removeEventListener('mousedown', closeOnOutsideClick);
  }, [moreOpen]);

  const runMoreAction = (action: () => void, restoreFocus: boolean) => {
    action();
    restoreMoreFocusRef.current = restoreFocus;
    setMoreOpen(false);
  };

  return (
    <header
      aria-label="调用链命令栏"
      className="chain-command-bar border-b border-[var(--border)] bg-[var(--background)]"
    >
      <div className="chain-command-bar__identity min-w-0">
        <h1 data-technical className="truncate text-base font-semibold">
          {title}
        </h1>
        {description ? (
          <p className="chain-command-bar__description truncate text-sm text-[var(--muted)]">
            {description}
          </p>
        ) : null}
        <div className="chain-command-bar__metadata flex gap-x-3 text-xs text-[var(--muted)]">
          {project ? <span data-technical>{project}</span> : null}
          {uri ? <span data-technical>{uri}</span> : null}
          <span data-technical>{entryType}</span>
          {methodHash ? <span data-technical>{methodHash}</span> : null}
        </div>
      </div>

      <div className="chain-command-bar__actions">
        <ChainViewSwitch
          value={view}
          onChange={onViewChange}
          split={split}
          onSplitChange={onSplitChange}
        />
        {filters}
        <button
          ref={evidenceButtonRef}
          type="button"
          aria-label="证据"
          aria-pressed={evidencePinned}
          onClick={onOpenEvidence}
        >
          证据
        </button>
        <button
          type="button"
          aria-label="收藏链路"
          aria-pressed={favoritePressed}
          aria-busy={favoritePending || undefined}
          disabled={!favoriteReady || favoritePending}
          onClick={onToggleFavorite}
        >
          {favoritePressed ? '取消收藏' : '收藏链路'}
        </button>
        <button
          type="button"
          data-accent="solid"
          aria-busy={summaryPending || undefined}
          disabled={summaryPending}
          onClick={onGenerateSummary}
        >
          生成摘要
        </button>

        <div ref={moreRootRef} className="relative">
          <button
            ref={moreButtonRef}
            type="button"
            aria-label="更多操作"
            aria-haspopup="menu"
            aria-expanded={moreOpen}
            aria-controls={moreMenuId}
            onClick={() => {
              restoreMoreFocusRef.current = true;
              setMoreOpen((current) => !current);
            }}
          >
            更多操作
          </button>
          {moreOpen && typeof document !== 'undefined'
            ? createPortal(
                <div
                  ref={moreMenuRef}
                  id={moreMenuId}
                  data-chain-workbench
                  role="menu"
                  aria-label="更多操作"
                  className="trace-command-menu fixed z-40 grid min-w-36 overflow-y-auto"
                  style={moreMenuPosition}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape') {
                      event.preventDefault();
                      restoreMoreFocusRef.current = true;
                      setMoreOpen(false);
                      return;
                    }
                    if (
                      event.key !== 'ArrowDown' &&
                      event.key !== 'ArrowUp' &&
                      event.key !== 'Home' &&
                      event.key !== 'End'
                    )
                      return;

                    const items = Array.from(
                      event.currentTarget.querySelectorAll<HTMLButtonElement>(
                        '[role="menuitem"]:not([disabled])'
                      )
                    );
                    if (items.length === 0) return;
                    event.preventDefault();
                    const currentIndex = Math.max(
                      0,
                      items.indexOf(document.activeElement as HTMLButtonElement)
                    );
                    const nextIndex =
                      event.key === 'Home'
                        ? 0
                        : event.key === 'End'
                          ? items.length - 1
                          : event.key === 'ArrowDown'
                            ? (currentIndex + 1) % items.length
                            : (currentIndex - 1 + items.length) % items.length;
                    items[nextIndex]?.focus();
                  }}
                >
                  <button
                    ref={firstMenuItemRef}
                    type="button"
                    role="menuitem"
                    onClick={() => runMoreAction(onCopyLink, true)}
                  >
                    复制链接
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMoreAction(onViewYaml, false)}
                  >
                    查看 YAML
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMoreAction(onCopyYaml, true)}
                  >
                    复制 YAML
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => runMoreAction(onDownloadYaml, true)}
                  >
                    下载 YAML
                  </button>
                </div>,
                document.body
              )
            : null}
        </div>
      </div>
    </header>
  );
}
