import { forwardRef, type InputHTMLAttributes } from 'react';
import { cn } from '@/lib/utils';

export type InputProps = InputHTMLAttributes<HTMLInputElement>;

export const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { className, type, ...props },
  ref,
) {
  return (
    <input
      ref={ref}
      type={type}
      className={cn(
        'box-border w-full rounded-md border border-solid border-border-default bg-surface-base px-4 py-2 font-sans text-base leading-body-sm text-text-strong shadow-ring outline-hidden transition-shadow duration-instant placeholder:text-text-subtle focus-visible:shadow-focus disabled:cursor-not-allowed disabled:bg-surface-muted disabled:text-text-muted disabled:opacity-50 aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none md:text-sm',
        className,
      )}
      data-slot="input"
      {...props}
    />
  );
});
