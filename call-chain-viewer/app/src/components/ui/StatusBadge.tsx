import type React from 'react';

export type StatusTone = 'neutral' | 'info' | 'success' | 'warning' | 'danger';

export interface StatusBadgeProps {
  tone: StatusTone;
  children: React.ReactNode;
  icon?: React.ReactNode;
}

const toneMarkers: Record<StatusTone, string> = {
  neutral: '•',
  info: 'i',
  success: '✓',
  warning: '!',
  danger: '×',
};

export function StatusBadge({ tone, children, icon }: StatusBadgeProps) {
  return (
    <span className="status-badge" data-tone={tone}>
      <span className="status-badge__marker" data-status-marker aria-hidden="true">
        {icon ?? toneMarkers[tone]}
      </span>
      <span>{children}</span>
    </span>
  );
}
