import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import type { ComponentProps } from 'react';

import { cn } from '@/lib/utils';

const badgeVariants = cva(
  'inline-flex! w-fit shrink-0! items-center! justify-center! gap-1! overflow-hidden rounded-lg border border-solid px-3! py-1! font-sans! text-xs! font-medium! leading-label whitespace-nowrap transition-colors duration-instant outline-none! focus-visible:shadow-focus aria-invalid:border-status-error-ring [&>svg]:pointer-events-none [&>svg]:size-4',
  {
    variants: {
      variant: {
        default: 'border-border-hairline bg-surface-muted text-text-default',
        primary: 'border-action-primary bg-action-primary text-text-inverse',
        outline: 'border-border-default bg-surface-base text-text-default',
        destructive:
          'border-status-error-ring bg-status-error-surface text-status-error-text',
      },
    },
    defaultVariants: {
      variant: 'default',
    },
  },
);

function Badge({
  className,
  variant = 'default',
  asChild = false,
  ...props
}: ComponentProps<'span'> &
  VariantProps<typeof badgeVariants> & { asChild?: boolean }) {
  const Comp = asChild ? Slot : 'span';

  return (
    <Comp
      data-slot="badge"
      data-variant={variant}
      className={cn(badgeVariants({ variant }), className)}
      {...props}
    />
  );
}

export { Badge };
