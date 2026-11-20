import type { ComponentPropsWithoutRef, InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';
import { Checkbox } from './Checkbox';
import { Input } from './Input';
import { Label } from './Label';
import { NativeSelect } from './Select';
import { Textarea } from './Textarea';

interface FieldWrapperProps {
  id: string;
  label: string;
  error?: string;
  hint?: string;
  required?: boolean;
  children: ReactNode;
}

export function Field({ id, label, error, hint, required, children }: FieldWrapperProps) {
  return (
    <div className="flex! flex-col! gap-1!" data-slot="field">
      <Label htmlFor={id}>
        {label}
        {required ? <span aria-hidden="true"> *</span> : null}
      </Label>
      {children}
      {hint && !error ? (
        <span id={`${id}-hint`} className="text-xs! leading-body-sm text-text-subtle">
          {hint}
        </span>
      ) : null}
      {error ? (
        <span
          id={`${id}-error`}
          className="text-xs! font-medium! leading-body-sm text-status-error-text"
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
  label: string;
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

interface TextareaFieldProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  id: string;
  label: string;
  error?: string;
  hint?: string;
}

export function TextareaField({
  id,
  label,
  error,
  hint,
  required,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: TextareaFieldProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;
  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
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
        {...rest}
      >
        {children}
      </NativeSelect>
    </Field>
  );
}

interface CheckboxFieldProps extends ComponentPropsWithoutRef<typeof Checkbox> {
  id: string;
  label: string;
  error?: string;
  hint?: string;
  required?: boolean;
}

export function CheckboxField({
  id,
  label,
  error,
  hint,
  required,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: CheckboxFieldProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;

  return (
    <div className="flex! flex-col! gap-1!" data-slot="field">
      <div className="flex! items-center! gap-2!">
        <Checkbox
          id={id}
          required={required}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={describedBy}
          {...rest}
        />
        <Label htmlFor={id}>
          {label}
          {required ? <span aria-hidden="true"> *</span> : null}
        </Label>
      </div>
      {hint && !error ? (
        <span id={`${id}-hint`} className="text-xs! leading-body-sm text-text-subtle">
          {hint}
        </span>
      ) : null}
      {error ? (
        <span
          id={`${id}-error`}
          className="text-xs! font-medium! leading-body-sm text-status-error-text"
          role="alert"
        >
          {error}
        </span>
      ) : null}
    </div>
  );
}
