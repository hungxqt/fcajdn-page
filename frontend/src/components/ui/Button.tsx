import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import { LoaderCircle } from 'lucide-react';
import {
  forwardRef,
  type ButtonHTMLAttributes,
  type MouseEvent,
  type ReactNode,
} from 'react';
import { cn } from '@/lib/utils';

export type ButtonVariant = 'primary' | 'secondary' | 'outline' | 'destructive' | 'destructive-outline';
export type ButtonSize = 'sm' | 'md' | 'lg';

// Exported for shadcn-compatible composition by link and icon-button wrappers.
// eslint-disable-next-line react-refresh/only-export-components
export const buttonVariants = cva(
  'relative inline-flex box-border appearance-none items-center justify-center gap-2 rounded-lg border-solid font-sans text-sm font-medium leading-label transition-colors duration-instant outline-hidden focus-visible:shadow-focus disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 aria-disabled:cursor-not-allowed aria-disabled:opacity-50 motion-reduce:transition-none',
  {
    variants: {
      variant: {
        primary:
          'border border-action-primary bg-action-primary text-text-inverse hover:border-action-primary-hover hover:bg-action-primary-hover active:border-action-primary-hover active:bg-action-primary-hover',
        secondary:
          'border border-border-hairline bg-action-secondary text-text-default hover:border-border-default hover:bg-action-secondary-hover active:bg-surface-hover',
        outline:
          'border border-border-default bg-surface-base text-text-strong shadow-ring hover:bg-surface-muted active:bg-surface-hover',
        destructive:
          'border border-status-error-ring bg-surface-base text-status-error-text shadow-ring-error hover:bg-status-error-surface active:bg-status-error-surface',
        'destructive-outline':
          'border border-status-error-ring bg-surface-base text-status-error-text shadow-ring-error hover:bg-status-error-surface active:bg-status-error-surface',
      },
      size: {
        sm: 'h-control-sm px-5',
        md: 'h-control-md px-7',
        lg: 'h-control-lg px-7',
      },
    },
    defaultVariants: {
      variant: 'primary',
      size: 'md',
    },
  },
);

export interface ButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    Omit<VariantProps<typeof buttonVariants>, 'variant' | 'size'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  loading?: boolean;
  asChild?: boolean;
  children: ReactNode;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = 'primary',
    size = 'md',
    loading = false,
    disabled = false,
    className,
    type = 'button',
    asChild = false,
    children,
    onClick,
    'aria-disabled': ariaDisabled,
    ...rest
  },
  ref,
) {
  const unavailable = disabled || loading || ariaDisabled === true || ariaDisabled === 'true';
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    if (unavailable) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    onClick?.(event);
  };
  const sharedProps = {
    className: cn(buttonVariants({ variant, size }), className),
    'data-slot': 'button',
    'aria-busy': loading || undefined,
    'aria-disabled': unavailable || undefined,
  } as const;

  if (asChild) {
    return (
      <Slot ref={ref} {...rest} {...sharedProps} onClick={handleClick}>
        {children}
      </Slot>
    );
  }

  return (
    <button
      ref={ref}
      type={type}
      disabled={disabled || (loading && type === 'submit')}
      {...rest}
      {...sharedProps}
      onClick={handleClick}
    >
      {loading ? (
        <>
          <LoaderCircle
            className="absolute size-ext-16 animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
          <span className="invisible">{children}</span>
          <span className="sr-only">Processing</span>
        </>
      ) : (
        children
      )}
    </button>
  );
});
