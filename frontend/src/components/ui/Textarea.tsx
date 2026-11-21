import { forwardRef, type TextareaHTMLAttributes } from 'react';
import { cn } from '@/lib/utils';

export type TextareaProps = TextareaHTMLAttributes<HTMLTextAreaElement>;

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaProps>(function Textarea(
  { className, ...props },
  ref,
) {
  return (
    <textarea
      ref={ref}
      className={cn(
        'box-border min-h-ext-64 w-full resize-y rounded-md border border-solid border-border-default bg-surface-base px-4 py-2 font-sans text-base leading-body-sm text-text-strong shadow-ring outline-hidden transition-shadow duration-instant placeholder:text-text-subtle focus-visible:shadow-focus disabled:cursor-not-allowed disabled:bg-surface-muted disabled:text-text-muted disabled:opacity-50 aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none md:text-sm',
        className,
      )}
      data-slot="textarea"
      {...props}
    />
  );
});
