import type { InputHTMLAttributes, ReactNode, RefAttributes, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';
import { Input } from './Input';
import { DateTime24Input } from './DateTime24Input';
import { Label } from './Label';
import { NativeSelect } from './NativeSelect';
import { Textarea } from './Textarea';
import { cn } from '@/lib/utils';

interface FieldWrapperProps {
  id: string;
  label: ReactNode;
  error?: string;
  hint?: string;
  persistentHint?: boolean;
  required?: boolean;
  children: ReactNode;
}

export function Field({
  id,
  label,
  error,
  hint,
  persistentHint = false,
  required,
  children,
}: FieldWrapperProps) {
  const showHint = Boolean(hint) && (persistentHint || !error);
  return (
    <div className="ui-flex min-w-0 ui-flex-col gap-1.5" data-slot="field">
      <Label htmlFor={id}>
        {label}
        {required ? <span aria-hidden="true"> *</span> : null}
      </Label>
      {children}
      {showHint ? (
        <span id={`${id}-hint`} className="ui-text-xs leading-body-sm text-text-subtle">
          {hint}
        </span>
      ) : null}
      {error ? (
        <span
          id={`${id}-error`}
          className="ui-text-xs wrap-anywhere font-medium leading-body-sm text-status-error-text"
          role="alert"
        >
          {error}
        </span>
      ) : null}
    </div>
  );
}

interface TextInputProps extends InputHTMLAttributes<HTMLInputElement> {
  id: string;
  label: ReactNode;
  error?: string;
  hint?: string;
}

export function TextInput({
  id,
  label,
  error,
  hint,
  required,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: TextInputProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;
  if (rest.type === 'datetime-local') {
    const { type: _type, value, ...dateTimeRest } = rest;
    void _type;
    return (
      <Field id={id} label={label} error={error} hint={hint} required={required}>
        <DateTime24Input
          id={id}
          required={required}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={describedBy}
          value={typeof value === 'string' ? value : undefined}
          {...dateTimeRest}
        />
      </Field>
    );
  }
  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
      <Input
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        {...rest}
      />
    </Field>
  );
}

interface TextareaFieldProps extends TextareaHTMLAttributes<HTMLTextAreaElement>, RefAttributes<HTMLTextAreaElement> {
  id: string;
  label: string;
  error?: string;
  hint?: string;
  persistentHint?: boolean;
}

export function TextareaField({
  id,
  label,
  error,
  hint,
  persistentHint = false,
  required,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: TextareaFieldProps) {
  const hintId = hint && (persistentHint || !error) ? `${id}-hint` : undefined;
  const errorId = error ? `${id}-error` : undefined;
  const describedBy =
    [ariaDescribedBy, errorId, hintId]
      .filter(Boolean)
      .join(' ') || undefined;
  return (
    <Field id={id} label={label} error={error} hint={hint} persistentHint={persistentHint} required={required}>
      <Textarea
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        {...rest}
      />
    </Field>
  );
}

interface SelectFieldProps extends SelectHTMLAttributes<HTMLSelectElement> {
  id: string;
  label: string;
  error?: string;
  hint?: string;
  children: ReactNode;
}

export function SelectField({
  id,
  label,
  error,
  hint,
  required,
  children,
  className,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: SelectFieldProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;
  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
      <NativeSelect
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        className={cn('w-full', className)}
        {...rest}
      >
        {children}
      </NativeSelect>
    </Field>
  );
}
