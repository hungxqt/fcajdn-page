import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import { LoaderCircle } from 'lucide-react';
import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { cn } from '@/lib/utils';

export type ButtonVariant = 'primary' | 'secondary' | 'outline' | 'destructive' | 'destructive-outline';
export type ButtonSize = 'sm' | 'md' | 'lg';

// Exported for shadcn-compatible composition by link and icon-button wrappers.
// eslint-disable-next-line react-refresh/only-export-components
export const buttonVariants = cva(
  'relative m-0! inline-flex! box-border appearance-none items-center! justify-center! gap-2! whitespace-nowrap rounded-lg border-solid font-sans! text-sm! font-medium! leading-label transition-colors duration-instant outline-none! focus-visible:shadow-focus disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none',
  {
    variants: {
      variant: {
        primary:
          'border border-action-primary bg-action-primary text-text-inverse! hover:border-action-primary-hover hover:bg-action-primary-hover active:border-action-primary-hover active:bg-action-primary-hover',
        secondary:
          'border border-border-hairline bg-action-secondary text-text-default! hover:border-border-default hover:bg-action-secondary-hover active:bg-surface-hover',
        outline:
          'border border-border-default bg-surface-base text-text-strong! shadow-ring hover:bg-surface-muted active:bg-surface-hover',
        destructive:
          'border border-status-error-ring bg-status-error-text text-text-inverse! hover:border-status-error-hover hover:bg-status-error-hover active:border-status-error-hover active:bg-status-error-hover',
        'destructive-outline':
          'border border-status-error-ring bg-surface-base text-status-error-text! shadow-ring-error hover:bg-status-error-surface active:bg-status-error-surface',
      },
      size: {
        sm: 'min-h-ext-32 px-5! py-1!',
        md: 'px-7! py-2!',
        lg: 'px-7! py-4!',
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
    disabled,
    className,
    type = 'button',
    asChild = false,
    children,
    onClick,
    ...rest
  },
  ref,
) {
  if (asChild) {
    return (
      <Slot className={cn(buttonVariants({ variant, size }), className)} data-slot="button">
        {children}
      </Slot>
    );
  }

  return (
    <button
      ref={ref}
      type={type}
      className={cn(buttonVariants({ variant, size }), className)}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      data-slot="button"
      onClick={loading ? undefined : onClick}
      {...rest}
    >
      {loading ? (
        <>
          <LoaderCircle
            className="absolute size-ext-16 animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
          <span className="invisible">{children}</span>
          <span className="sr-only">Đang xử lý</span>
        </>
      ) : (
        children
      )}
    </button>
  );
});
