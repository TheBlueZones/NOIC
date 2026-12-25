export interface LoadingStateProps {
  label: string;
  rows?: number;
}

export function LoadingState({ label, rows = 3 }: LoadingStateProps) {
  const rowCount = Math.max(1, Math.floor(rows));

  return (
    <div className="loading-state" role="status" aria-label={label}>
      {Array.from({ length: rowCount }, (_, index) => (
        <span key={index} className="loading-state__row" data-testid="loading-row" aria-hidden="true" />
      ))}
    </div>
  );
}
