// Mermaid 流程图渲染组件 — 检测 markdown 中的 mermaid 代码块并渲染为 SVG

'use client';

import { useEffect, useRef, useState } from 'react';
import DOMPurify from 'dompurify';

interface MermaidRendererProps {
  content: string;
}

/** Keeps generated diagrams in the SVG-only subset before inserting them into the page. */
export function sanitizeMermaidSvg(svg: string): string {
  return DOMPurify.sanitize(svg, {
    USE_PROFILES: { svg: true, svgFilters: true },
    FORBID_TAGS: ['foreignObject', 'script'],
  });
}

/** 从 markdown 文本中提取 mermaid 代码块和普通文本 */
function parseContent(
  content: string
): { type: 'text' | 'mermaid'; value: string }[] {
  const parts: { type: 'text' | 'mermaid'; value: string }[] = [];
  const regex = /```mermaid\s*\n([\s\S]*?)```/g;
  let lastIndex = 0;
  let match;

  while ((match = regex.exec(content)) !== null) {
    if (match.index > lastIndex) {
      parts.push({
        type: 'text',
        value: content.slice(lastIndex, match.index),
      });
    }
    parts.push({ type: 'mermaid', value: match[1].trim() });
    lastIndex = match.index + match[0].length;
  }

  if (lastIndex < content.length) {
    parts.push({ type: 'text', value: content.slice(lastIndex) });
  }

  return parts;
}

function MermaidBlock({ code }: { code: string }) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;

    async function render() {
      try {
        setError(null);
        const mermaid = (await import('mermaid')).default;
        mermaid.initialize({
          startOnLoad: false,
          theme: document.documentElement.classList.contains('dark')
            ? 'dark'
            : 'default',
          securityLevel: 'strict',
        });

        const id = `mermaid-${Date.now()}-${Math.random().toString(36).slice(2)}`;
        const { svg } = await mermaid.render(id, code);

        if (!cancelled && containerRef.current) {
          containerRef.current.innerHTML = sanitizeMermaidSvg(svg);
        }
      } catch (e) {
        if (!cancelled) {
          setError(e instanceof Error ? e.message : 'Mermaid 渲染失败');
        }
      }
    }

    render();
    return () => {
      cancelled = true;
    };
  }, [code]);

  if (error) {
    return (
      <div className="p-3 rounded-lg bg-red-50 dark:bg-red-900/20 text-red-600 dark:text-red-400 text-sm">
        <div className="font-medium mb-1">流程图渲染失败</div>
        <pre className="text-xs overflow-auto">{code}</pre>
      </div>
    );
  }

  return (
    <div
      ref={containerRef}
      className="my-3 p-4 rounded-lg overflow-auto"
      style={{ background: 'var(--card)', border: '1px solid var(--border)' }}
    />
  );
}

export function MermaidRenderer({ content }: MermaidRendererProps) {
  const parts = parseContent(content);

  // 没有 mermaid 代码块，直接返回纯文本
  if (parts.every((p) => p.type === 'text')) {
    return (
      <div className="whitespace-pre-wrap text-gray-700 dark:text-gray-300">
        {content}
      </div>
    );
  }

  return (
    <div>
      {parts.map((part, i) =>
        part.type === 'text' ? (
          <div
            key={i}
            className="whitespace-pre-wrap text-gray-700 dark:text-gray-300"
          >
            {part.value}
          </div>
        ) : (
          <MermaidBlock key={i} code={part.value} />
        )
      )}
    </div>
  );
}
