'use client';

import {
  useCallback,
  useEffect,
  useRef,
  type ReactNode,
  type RefObject,
} from 'react';
import type {
  ChainEvidenceMode,
  ChainView,
} from '@/lib/chain-url-state';
import type {
  ChainEvidenceAction,
  ChainEvidencePresentation,
} from './ChainWorkbenchShell';

export interface ChainEvidencePanelProps {
  presentation: ChainEvidencePresentation;
  visible: boolean;
  view: ChainView;
  evidenceMode: ChainEvidenceMode | undefined;
  triggerRef: RefObject<HTMLButtonElement | null>;
  regionRef: RefObject<HTMLDivElement | null>;
  onAction: (action: ChainEvidenceAction) => void;
  children: ReactNode;
}

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

export function ChainEvidencePanel({
  presentation,
  visible,
  view,
  evidenceMode,
  triggerRef,
  regionRef,
  onAction,
  children,
}: ChainEvidencePanelProps) {
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const wasModalRef = useRef(false);
  const modal = visible && presentation !== 'pinned';
  const restoreTriggerFocus = useCallback(() => {
    queueMicrotask(() => {
      if (triggerRef.current?.isConnected) triggerRef.current.focus();
    });
  }, [triggerRef]);
  const requestClose = useCallback(() => {
    onAction('close');
    restoreTriggerFocus();
  }, [onAction, restoreTriggerFocus]);
  const requestUnpin = useCallback(() => {
    onAction('unpin');
    restoreTriggerFocus();
  }, [onAction, restoreTriggerFocus]);

  useEffect(() => {
    const wasModal = wasModalRef.current;
    wasModalRef.current = modal;
    if (modal && !wasModal) closeButtonRef.current?.focus();
  }, [modal]);

  useEffect(() => {
    if (!modal) return undefined;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        requestClose();
        return;
      }
      if (event.key !== 'Tab') return;

      const region = regionRef.current;
      if (!region) return;
      const focusable = Array.from(
        region.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)
      ).filter(
        (element) =>
          !element.hasAttribute('hidden') &&
          element.getAttribute('aria-hidden') !== 'true'
      );
      const first = focusable[0] ?? closeButtonRef.current;
      const last = focusable[focusable.length - 1] ?? closeButtonRef.current;
      if (!first || !last) return;

      const activeElement = window.document.activeElement;
      if (
        event.shiftKey &&
        (activeElement === first || !region.contains(activeElement))
      ) {
        event.preventDefault();
        last.focus();
      } else if (
        !event.shiftKey &&
        (activeElement === last || !region.contains(activeElement))
      ) {
        event.preventDefault();
        first.focus();
      }
    };
    window.document.addEventListener('keydown', handleKeyDown);
    return () => window.document.removeEventListener('keydown', handleKeyDown);
  }, [modal, regionRef, requestClose]);

  return (
    <>
      {modal ? (
        <div
          data-chain-evidence-backdrop
          aria-hidden="true"
          onMouseDown={(event) => {
            event.preventDefault();
            requestClose();
          }}
          className="fixed inset-0 z-40 bg-black/35"
        />
      ) : null}
      <div
        ref={regionRef}
        role={presentation === 'pinned' ? 'complementary' : 'dialog'}
        aria-modal={modal ? 'true' : undefined}
        aria-label="调用链证据"
        hidden={!visible}
        inert={!visible ? true : undefined}
        data-chain-evidence-region
        data-chain-evidence-presentation={presentation}
        className={
          presentation === 'pinned'
            ? 'chain-evidence-panel min-h-0 min-w-0 overflow-y-auto border-l border-[var(--line)] bg-[var(--panel)]'
            : 'chain-evidence-panel fixed inset-y-0 right-0 z-50 flex flex-col overflow-hidden border-l border-[var(--line)] bg-[var(--panel)]'
        }
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-[var(--line)] p-2">
          {modal ? (
            <button
              ref={closeButtonRef}
              type="button"
              aria-label="关闭证据"
              onClick={requestClose}
              className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold text-[var(--text)]"
            >
              关闭
            </button>
          ) : null}
          {view === 'tree' ? (
            <button
              type="button"
              aria-label={
                evidenceMode === 'pinned' ? '取消固定证据' : '固定证据'
              }
              onClick={
                evidenceMode === 'pinned'
                  ? requestUnpin
                  : () => onAction('pin')
              }
              className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold text-[var(--text)]"
            >
              {evidenceMode === 'pinned' ? '取消固定证据' : '固定证据'}
            </button>
          ) : null}
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
      </div>
    </>
  );
}
