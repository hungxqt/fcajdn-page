import { cva, type VariantProps } from 'class-variance-authority';
import {
  forwardRef,
  type ButtonHTMLAttributes,
  type MouseEvent,
  type ReactNode,
} from 'react';
import { cn } from '@/lib/utils';

const toggleVariants = cva(
  'inline-flex h-control-sm box-border appearance-none items-center justify-center gap-1 rounded-lg border border-solid px-5 font-sans text-sm font-medium leading-label outline-hidden transition-colors duration-instant focus-visible:shadow-focus disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none',
  {
    variants: {
      variant: {
        tab: 'whitespace-nowrap border-transparent bg-transparent text-text-muted data-[state=on]:border-border-hairline data-[state=on]:bg-surface-base data-[state=on]:text-text-strong data-[state=on]:shadow-card',
        toggle:
          'border-transparent bg-transparent text-text-muted hover:bg-surface-muted hover:text-text-strong data-[state=on]:border-action-primary data-[state=on]:bg-action-primary data-[state=on]:text-text-inverse',
      },
    },
    defaultVariants: { variant: 'toggle' },
  },
);

export interface ToggleProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof toggleVariants> {
  pressed?: boolean;
  selected?: boolean;
  onPressedChange?: (pressed: boolean) => void;
  children: ReactNode;
}

export const Toggle = forwardRef<HTMLButtonElement, ToggleProps>(function Toggle(
  {
    pressed,
    selected,
    onPressedChange,
    onClick,
    variant = 'toggle',
    className,
    type = 'button',
    children,
    ...rest
  },
  ref,
) {
  const active = selected ?? pressed ?? false;
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    onClick?.(event);
    if (!event.defaultPrevented) onPressedChange?.(!active);
  };

  return (
    <button
      ref={ref}
      type={type}
      aria-pressed={pressed === undefined ? undefined : pressed}
      data-state={active ? 'on' : 'off'}
      data-slot="toggle"
      className={cn(toggleVariants({ variant }), className)}
      onClick={handleClick}
      {...rest}
    >
      {children}
    </button>
  );
});
