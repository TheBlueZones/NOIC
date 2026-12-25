'use client';

import { useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { toYaml } from '@/lib/dsl';
import type { CallChainDoc } from '@/types/dsl';

export interface ChainYamlDrawerProps {
  open: boolean;
  document: CallChainDoc;
  onClose: () => void;
  returnFocusRef?: RefObject<HTMLElement | null>;
}

function yamlFor(document: CallChainDoc): string {
  return toYaml(document);
}

function legacyCopyText(text: string) {
  if (typeof window.document.execCommand !== 'function') {
    throw new Error('Legacy clipboard API is unavailable');
  }

  const textarea = window.document.createElement('textarea');
  textarea.value = text;
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  window.document.body.appendChild(textarea);
  textarea.select();
  try {
    if (!window.document.execCommand('copy')) {
      throw new Error('Legacy clipboard copy failed');
    }
  } finally {
    textarea.remove();
  }
}

export async function copyChainYaml(document: CallChainDoc): Promise<void> {
  const yaml = yamlFor(document);
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(yaml);
      return;
    } catch {
      legacyCopyText(yaml);
      return;
    }
  }

  legacyCopyText(yaml);
}

function yamlFilename(document: CallChainDoc): string {
  const handler = document.entry.handler || 'call-chain';
  return `${handler.replace(/#/g, '-').replace(/[^a-zA-Z0-9._-]/g, '-')}.chain.yaml`;
}

export function downloadChainYaml(document: CallChainDoc): void {
  const blob = new Blob([yamlFor(document)], { type: 'text/yaml;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const anchor = window.document.createElement('a');
  anchor.href = url;
  anchor.download = yamlFilename(document);
  anchor.style.display = 'none';
  window.document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  URL.revokeObjectURL(url);
}

export function ChainYamlDrawer({
  open,
  document,
  onClose,
  returnFocusRef,
}: ChainYamlDrawerProps) {
  const [copied, setCopied] = useState(false);
  const [copyError, setCopyError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const yaml = useMemo(() => yamlFor(document), [document]);

  useEffect(() => {
    const wasOpen = wasOpenRef.current;
    wasOpenRef.current = open;

    if (open && !wasOpen) {
      const activeElement = window.document.activeElement;
      openerRef.current =
        returnFocusRef?.current ??
        (activeElement instanceof HTMLElement &&
        activeElement !== window.document.body
          ? activeElement
          : null);
      closeButtonRef.current?.focus();
      return;
    }

    if (!open && wasOpen) {
      const opener = openerRef.current;
      openerRef.current = null;
      queueMicrotask(() => {
        if (opener?.isConnected) opener.focus();
      });
    }
  }, [open, returnFocusRef]);

  useEffect(() => {
    if (!open) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
        return;
      }
      if (event.key !== 'Tab') return;

      const dialog = dialogRef.current;
      if (!dialog) return;
      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
        )
      ).filter(
        (element) =>
          !element.hasAttribute('hidden') &&
          element.getAttribute('aria-hidden') !== 'true'
      );
      if (focusable.length === 0) {
        event.preventDefault();
        closeButtonRef.current?.focus();
        return;
      }

      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const activeElement = window.document.activeElement;
      if (
        event.shiftKey &&
        (activeElement === first || !dialog.contains(activeElement))
      ) {
        event.preventDefault();
        last.focus();
      } else if (
        !event.shiftKey &&
        (activeElement === last || !dialog.contains(activeElement))
      ) {
        event.preventDefault();
        first.focus();
      }
    };
    window.document.addEventListener('keydown', onKeyDown);
    return () => window.document.removeEventListener('keydown', onKeyDown);
  }, [onClose, open]);

  useEffect(() => {
    if (!copied) return undefined;
    const timeout = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timeout);
  }, [copied]);

  if (!open) return null;

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-label="调用链 YAML"
      className="fixed inset-0 z-50 flex justify-end bg-black/40 p-3"
      onMouseDown={(event) => {
        if (event.currentTarget === event.target) onClose();
      }}
    >
      <section className="flex h-full w-full max-w-2xl flex-col overflow-hidden rounded-lg border border-[var(--line)] bg-[var(--panel)] shadow-2xl">
        <header className="flex items-center justify-between gap-3 border-b border-[var(--line)] px-4 py-3">
          <h2 className="text-sm font-semibold text-[var(--text)]">调用链 YAML</h2>
          <button
            ref={closeButtonRef}
            type="button"
            aria-label="关闭 YAML"
            onClick={onClose}
            className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold text-[var(--text)]"
          >
            关闭
          </button>
        </header>
        <pre className="min-h-0 flex-1 overflow-auto whitespace-pre-wrap break-words p-4 font-mono text-xs text-[var(--text)]">
          {yaml}
        </pre>
        <footer className="flex items-center gap-2 border-t border-[var(--line)] px-4 py-3">
          <button
            type="button"
            aria-label="复制 YAML"
            onClick={() => {
              setCopied(false);
              setCopyError(null);
              void copyChainYaml(document)
                .then(() => setCopied(true))
                .catch(() => setCopyError('复制失败，请检查浏览器权限'));
            }}
            className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-3 py-1.5 text-xs font-semibold text-[var(--text)]"
          >
            复制 YAML
          </button>
          <button
            type="button"
            aria-label="下载 YAML"
            onClick={() => downloadChainYaml(document)}
            className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-3 py-1.5 text-xs font-semibold text-[var(--text)]"
          >
            下载 YAML
          </button>
          {copied ? <span role="status" className="text-xs text-[var(--evidence)]">已复制</span> : null}
          {copyError ? (
            <span role="alert" className="text-xs text-[var(--risk)]">
              {copyError}
            </span>
          ) : null}
        </footer>
      </section>
    </div>
  );
}
