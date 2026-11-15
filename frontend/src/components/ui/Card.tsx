import type { CSSProperties, ReactNode } from 'react';

export function Card({
  id,
  children,
  className = '',
  compact = false,
  interactive = false,
  style,
}: {
  id?: string;
  children: ReactNode;
  className?: string;
  compact?: boolean;
  interactive?: boolean;
  style?: CSSProperties;
}) {
  return (
    <div
      id={id}
      style={style}
      className={`card ${compact ? 'card-compact' : ''} ${interactive ? 'card-interactive' : ''} ${className}`.trim()}
    >
      {children}
    </div>
  );
}

export type BadgeTone = 'neutral' | 'ink' | 'outline' | 'destructive';

export function Badge({
  children,
  tone = 'neutral',
  className = '',
}: {
  children: ReactNode;
  tone?: BadgeTone;
  className?: string;
}) {
  return <span className={`badge badge-${tone} ${className}`.trim()}>{children}</span>;
}
