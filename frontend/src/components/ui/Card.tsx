import { cva, type VariantProps } from 'class-variance-authority';
import type { CSSProperties, HTMLAttributes, ReactNode } from 'react';
import { cn } from '@/lib/utils';

const cardVariants = cva(
  'box-border rounded-md border border-solid border-border-hairline bg-surface-base text-text-default shadow-card',
  {
    variants: {
      compact: {
        true: 'px-5! py-4!',
        false: 'p-7!',
      },
      interactive: {
        true: 'transition-shadow duration-instant hover:shadow-ring focus-within:shadow-focus motion-reduce:transition-none',
        false: '',
      },
    },
    defaultVariants: {
      compact: false,
      interactive: false,
    },
  },
);

export interface CardProps extends HTMLAttributes<HTMLDivElement>, VariantProps<typeof cardVariants> {
  children: ReactNode;
  style?: CSSProperties;
}

export function Card({
  id,
  children,
  className,
  compact = false,
  interactive = false,
  style,
  ...rest
}: CardProps) {
  return (
    <div
      id={id}
      style={style}
      className={cn(cardVariants({ compact, interactive }), className)}
      data-slot="card"
      {...rest}
    >
      {children}
    </div>
  );
}

export type BadgeTone = 'neutral' | 'ink' | 'outline' | 'destructive';

const badgeVariants = cva(
  'inline-flex! box-border items-center! gap-1! rounded-lg border border-solid px-3! py-1! font-sans! text-xs! font-medium! leading-label',
  {
    variants: {
      tone: {
        neutral: 'border-border-hairline! bg-surface-muted! text-text-default!',
        ink: 'border-action-primary! bg-action-primary! text-text-inverse!',
        outline: 'border-border-default! bg-surface-base! text-text-default!',
        destructive: 'border-status-error-ring! bg-status-error-surface! text-status-error-text!',
      },
    },
    defaultVariants: {
      tone: 'neutral',
    },
  },
);

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {
  children: ReactNode;
  tone?: BadgeTone;
}

export function Badge({ children, tone = 'neutral', className, ...rest }: BadgeProps) {
  return (
    <span
      className={cn(badgeVariants({ tone }), 'badge', `badge-${tone}`, className)} data-slot="badge" {...rest}>
      {children}
    </span>
  );
}
