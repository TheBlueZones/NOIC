import { useId, type ReactNode } from 'react';

export interface EmptyStateProps {
  title: string;
  description: string;
  action?: ReactNode;
}

export function EmptyState({ title, description, action }: EmptyStateProps) {
  const titleId = useId();

  return (
    <section className="state-message state-message--empty" aria-labelledby={titleId}>
      <h2 id={titleId} className="state-message__title">
        {title}
      </h2>
      <p className="state-message__description">{description}</p>
      {action ? <div className="state-message__action">{action}</div> : null}
    </section>
  );
}
