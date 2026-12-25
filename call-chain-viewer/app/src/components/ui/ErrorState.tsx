import { useId } from 'react';

export interface ErrorStateProps {
  title: string;
  description: string;
  onRetry?: () => void;
  retryLabel?: string;
}

export function ErrorState({ title, description, onRetry, retryLabel = 'Retry' }: ErrorStateProps) {
  const titleId = useId();

  return (
    <section className="state-message state-message--error" aria-labelledby={titleId}>
      <h2 id={titleId} className="state-message__title">
        {title}
      </h2>
      <p className="state-message__description">{description}</p>
      {onRetry ? (
        <div className="state-message__action">
          <button type="button" onClick={onRetry}>
            {retryLabel}
          </button>
        </div>
      ) : null}
    </section>
  );
}
