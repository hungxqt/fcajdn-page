import * as CheckboxPrimitive from '@radix-ui/react-checkbox';
import { Check } from 'lucide-react';
import { forwardRef, type ComponentPropsWithoutRef, type ElementRef } from 'react';
import { cn } from '@/lib/utils';

export const Checkbox = forwardRef<
  ElementRef<typeof CheckboxPrimitive.Root>,
  ComponentPropsWithoutRef<typeof CheckboxPrimitive.Root>
>(function Checkbox({ className, ...props }, ref) {
  return (
    <CheckboxPrimitive.Root
      ref={ref}
      className={cn(
        'peer m-0! inline-flex! size-7 shrink-0! appearance-none items-center! justify-center! rounded-xs border border-solid border-border-default bg-surface-base p-0! text-text-inverse! shadow-ring outline-none! transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-action-primary data-[state=checked]:bg-action-primary aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none',
        className,
      )}
      data-slot="checkbox"
      {...props}
    >
      <CheckboxPrimitive.Indicator className="flex! items-center! justify-center! text-current">
        <Check className="size-ext-16" aria-hidden="true" />
      </CheckboxPrimitive.Indicator>
    </CheckboxPrimitive.Root>
  );
});
