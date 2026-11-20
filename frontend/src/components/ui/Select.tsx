import * as SelectPrimitive from '@radix-ui/react-select';
import { Check, ChevronDown, ChevronUp } from 'lucide-react';
import {
  forwardRef,
  type ComponentPropsWithoutRef,
  type ElementRef,
  type SelectHTMLAttributes,
} from 'react';
import { cn } from '@/lib/utils';

export const Select = SelectPrimitive.Root;
export const SelectGroup = SelectPrimitive.Group;
export const SelectValue = SelectPrimitive.Value;

export const SelectTrigger = forwardRef<
  ElementRef<typeof SelectPrimitive.Trigger>,
  ComponentPropsWithoutRef<typeof SelectPrimitive.Trigger>
>(function SelectTrigger({ className, children, ...props }, ref) {
  return (
    <SelectPrimitive.Trigger
      ref={ref}
      className={cn(
        'm-0! flex! box-border w-full! appearance-none items-center! justify-between! gap-2! rounded-md border border-solid border-border-default bg-surface-base px-4! py-2! font-sans! text-sm! leading-body-sm text-text-strong! shadow-ring outline-none! transition-shadow duration-instant data-[placeholder]:text-text-subtle focus-visible:shadow-focus disabled:cursor-not-allowed disabled:bg-surface-muted disabled:text-text-muted disabled:opacity-50 aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none',
        className,
      )}
      data-slot="select-trigger"
      {...props}
    >
      {children}
      <SelectPrimitive.Icon asChild>
        <ChevronDown className="size-ext-16 shrink-0! text-text-muted" aria-hidden="true" />
      </SelectPrimitive.Icon>
    </SelectPrimitive.Trigger>
  );
});

export const SelectContent = forwardRef<
  ElementRef<typeof SelectPrimitive.Content>,
  ComponentPropsWithoutRef<typeof SelectPrimitive.Content>
>(function SelectContent({ className, children, position = 'popper', ...props }, ref) {
  return (
    <SelectPrimitive.Portal>
      <SelectPrimitive.Content
        ref={ref}
        className={cn(
          'relative max-h-layout-reading-max overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base text-text-default shadow-overlay',
          position === 'popper' &&
            'data-[side=bottom]:translate-y-1 data-[side=left]:-translate-x-1 data-[side=right]:translate-x-1 data-[side=top]:-translate-y-1',
          className,
        )}
        position={position}
        data-slot="select-content"
        {...props}
      >
        <SelectPrimitive.ScrollUpButton className="flex! items-center! justify-center! py-1! text-text-muted">
          <ChevronUp className="size-ext-16" aria-hidden="true" />
        </SelectPrimitive.ScrollUpButton>
        <SelectPrimitive.Viewport
          className={cn(
            'p-1!',
            position === 'popper' &&
              'w-full! min-w-[var(--radix-select-trigger-width)] scroll-my-1!',
          )}
        >
          {children}
        </SelectPrimitive.Viewport>
        <SelectPrimitive.ScrollDownButton className="flex! items-center! justify-center! py-1! text-text-muted">
          <ChevronDown className="size-ext-16" aria-hidden="true" />
        </SelectPrimitive.ScrollDownButton>
      </SelectPrimitive.Content>
    </SelectPrimitive.Portal>
  );
});

export const SelectLabel = forwardRef<
  ElementRef<typeof SelectPrimitive.Label>,
  ComponentPropsWithoutRef<typeof SelectPrimitive.Label>
>(function SelectLabel({ className, ...props }, ref) {
  return (
    <SelectPrimitive.Label
      ref={ref}
      className={cn('px-4! py-2! text-sm! font-medium! leading-label text-text-default', className)}
      {...props}
    />
  );
});

export const SelectItem = forwardRef<
  ElementRef<typeof SelectPrimitive.Item>,
  ComponentPropsWithoutRef<typeof SelectPrimitive.Item>
>(function SelectItem({ className, children, ...props }, ref) {
  return (
    <SelectPrimitive.Item
      ref={ref}
      className={cn(
        'relative flex! min-h-ext-32 cursor-default select-none items-center! rounded-sm py-1! pr-7! pl-4! text-sm! leading-body-sm text-text-default outline-none! focus:bg-surface-muted focus:text-text-strong data-[disabled]:pointer-events-none data-[disabled]:opacity-50',
        className,
      )}
      data-slot="select-item"
      {...props}
    >
      <span className="absolute right-2! flex! size-ext-16 items-center! justify-center!">
        <SelectPrimitive.ItemIndicator>
          <Check className="size-ext-16" aria-hidden="true" />
        </SelectPrimitive.ItemIndicator>
      </span>
      <SelectPrimitive.ItemText>{children}</SelectPrimitive.ItemText>
    </SelectPrimitive.Item>
  );
});

export const SelectSeparator = forwardRef<
  ElementRef<typeof SelectPrimitive.Separator>,
  ComponentPropsWithoutRef<typeof SelectPrimitive.Separator>
>(function SelectSeparator({ className, ...props }, ref) {
  return (
    <SelectPrimitive.Separator
      ref={ref}
      className={cn('my-1! h-px bg-border-hairline', className)}
      {...props}
    />
  );
});

export type NativeSelectProps = SelectHTMLAttributes<HTMLSelectElement>;

export const NativeSelect = forwardRef<HTMLSelectElement, NativeSelectProps>(function NativeSelect(
  { className, children, ...props },
  ref,
) {
  return (
    <select
      ref={ref}
      className={cn(
        'm-0! box-border w-full! appearance-auto rounded-md border border-solid border-border-default bg-surface-base px-4! py-2! font-sans! text-sm! leading-body-sm text-text-strong! shadow-ring outline-none! transition-shadow duration-instant focus-visible:shadow-focus disabled:cursor-not-allowed disabled:bg-surface-muted disabled:text-text-muted disabled:opacity-50 aria-invalid:border-status-error-ring aria-invalid:shadow-ring-error motion-reduce:transition-none',
        className,
      )}
      data-slot="native-select"
      {...props}
    >
      {children}
    </select>
  );
});
