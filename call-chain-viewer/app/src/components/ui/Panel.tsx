import type React from 'react';

export interface PanelProps extends React.HTMLAttributes<HTMLElement> {
  as?: 'section' | 'article' | 'div';
  tone?: 'default' | 'raised';
}

export function Panel({ as: Component = 'section', tone = 'default', className, ...props }: PanelProps) {
  const classes = ['trace-panel', `trace-panel--${tone}`, className].filter(Boolean).join(' ');

  return <Component className={classes} {...props} />;
}
