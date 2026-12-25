import { useId, type ReactNode } from 'react';

export interface WorkspaceHeaderProps {
  title: string;
  description?: string;
  eyebrow?: string;
  metadata?: ReactNode;
  actions?: ReactNode;
}

export function WorkspaceHeader({
  title,
  description,
  eyebrow,
  metadata,
  actions,
}: WorkspaceHeaderProps) {
  const instanceId = useId();
  const titleId = `${instanceId}-title`;
  const descriptionId = `${instanceId}-description`;

  return (
    <header
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      data-workbench-header
      className="workbench-header border-b border-[var(--line)] bg-[var(--panel)] text-[var(--text)]"
    >
      <div className="workbench-header__identity">
        {eyebrow ? (
          <p className="workbench-header__eyebrow font-mono text-[11px] font-semibold uppercase tracking-[0.14em] text-[var(--text-muted)]">
            {eyebrow}
          </p>
        ) : null}
        <h1
          id={titleId}
          className="workbench-header__title truncate text-lg font-semibold"
        >
          {title}
        </h1>
        {description ? (
          <p
            id={descriptionId}
            className="workbench-header__description text-sm text-[var(--text-muted)]"
          >
            {description}
          </p>
        ) : null}
        {metadata ? (
          <div className="workbench-header__metadata text-xs text-[var(--text-muted)]">
            {metadata}
          </div>
        ) : null}
      </div>
      {actions ? (
        <div
          aria-label="工作区操作"
          data-workbench-header-actions
          className="workbench-header__actions"
        >
          {actions}
        </div>
      ) : null}
    </header>
  );
}
