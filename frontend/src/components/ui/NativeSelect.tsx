import { forwardRef, type SelectHTMLAttributes } from 'react';
import { cn } from '@/lib/utils';

export type NativeSelectProps = SelectHTMLAttributes<HTMLSelectElement>;

export const NativeSelect = forwardRef<HTMLSelectElement, NativeSelectProps>(function NativeSelect(
  { className, children, ...props },
  ref,
) {
  return (
    <select
      ref={ref}
      className={cn(
        'box-border appearance-auto rounded-md border border-solid border-border-default bg-surface-base px-4 py-2 font-sans text-base leading-body-sm text-text-strong shadow-ring outline-hidden transition-shadow duration-instant focus-visible:shadow-focus disabled:cursor-not-allowed disabled:bg-surface-muted disabled:text-text-muted disabled:opacity-50 aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none md:text-sm',
        className,
      )}
      data-slot="native-select"
      {...props}
    >
      {children}
    </select>
  );
});
