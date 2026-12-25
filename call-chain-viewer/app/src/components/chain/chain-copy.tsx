'use client';

import { useCallback, type ReactNode } from 'react';
import type { CallNode } from '@/types/dsl';
import { useCopyToast } from '@/components/CopyToast';

export function useCopyToClipboard() {
  const { showToast } = useCopyToast();

  const copy = useCallback(async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      if (typeof document.execCommand !== 'function') {
        throw new Error('Legacy clipboard API is unavailable');
      }
      const textarea = document.createElement('textarea');
      textarea.value = text;
      textarea.style.position = 'fixed';
      textarea.style.opacity = '0';
      document.body.appendChild(textarea);
      textarea.focus();
      textarea.select();
      try {
        if (!document.execCommand('copy')) {
          throw new Error('Legacy clipboard copy failed');
        }
      } finally {
        textarea.remove();
      }
    }
    showToast(text);
  }, [showToast]);

  return { copy };
}

export function useDoubleClickCopy() {
  const { copy } = useCopyToClipboard();
  const handleDoubleClick = useCallback((text: string, event: React.MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    void copy(text).catch(() => undefined);
  }, [copy]);
  return { handleDoubleClick };
}

export function HighlightText({ text, keyword }: { text: string; keyword: string }) {
  if (!keyword || !text) return <>{text}</>;
  const lowerText = text.toLowerCase();
  const lowerKeyword = keyword.toLowerCase();
  const parts: ReactNode[] = [];
  let start = 0;
  let index = lowerText.indexOf(lowerKeyword);
  while (index !== -1) {
    if (index > start) parts.push(text.slice(start, index));
    parts.push(
      <mark key={index} className="rounded-sm bg-yellow-300 px-0.5 text-inherit dark:bg-yellow-600">
        {text.slice(index, index + keyword.length)}
      </mark>,
    );
    start = index + keyword.length;
    index = lowerText.indexOf(lowerKeyword, start);
  }
  if (start < text.length) parts.push(text.slice(start));
  return <>{parts}</>;
}

export function formatCopyMethodPath(node: CallNode): string {
  const source = (node.call || node.fullMethod || '').trim();
  if (!source) return '';
  if (source.includes('#')) {
    const [rawClass, rawMethod] = source.split('#', 2);
    const className = rawClass.split('.').pop()?.trim() || rawClass.trim();
    const methodName = rawMethod.split('(')[0].trim();
    return methodName ? `${className}#${methodName}` : className;
  }
  const dotCall = source.match(/([A-Za-z0-9_$]+)\.([A-Za-z0-9_$]+)\s*\(/);
  return dotCall ? `${dotCall[1]}#${dotCall[2]}` : source;
}
