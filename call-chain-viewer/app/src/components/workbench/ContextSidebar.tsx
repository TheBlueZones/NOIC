import { useId, type ReactNode } from 'react';

export interface ContextSidebarProps {
  title: string;
  description?: string;
  children: ReactNode;
}

export function ContextSidebar({ title, description, children }: ContextSidebarProps) {
  const instanceId = useId();
  const titleId = `${instanceId}-title`;
  const descriptionId = `${instanceId}-description`;

  return (
    <aside
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      className="flex h-full min-h-0 flex-col border-r border-[var(--line)] bg-[var(--panel)] text-[var(--text)]"
    >
      <div className="shrink-0 border-b border-[var(--line)] px-4 py-3">
        <h2 id={titleId} className="text-sm font-semibold">{title}</h2>
        {description ? (
          <p id={descriptionId} className="mt-1 text-xs leading-5 text-[var(--text-muted)]">
            {description}
          </p>
        ) : null}
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-3">{children}</div>
    </aside>
  );
}
