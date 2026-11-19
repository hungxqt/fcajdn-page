import type { InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from 'react';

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
    <div className="field">
      <label className="field-label" htmlFor={id}>
        {label}
        {required ? <span aria-hidden="true"> *</span> : null}
      </label>
      {children}
      {hint && !error ? (
        <span id={`${id}-hint`} className="field-hint">
          {hint}
        </span>
      ) : null}
      {error ? (
        <span id={`${id}-error`} className="field-error" role="alert">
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
  className = '',
  'aria-describedby': ariaDescribedBy,
  ...rest
}: TextInputProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;
  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
      <input
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        className={`input ${error ? 'input-error' : ''} ${className}`.trim()}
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
  className = '',
  'aria-describedby': ariaDescribedBy,
  ...rest
}: TextareaFieldProps) {
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;
  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
      <textarea
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        className={`textarea ${error ? 'input-error' : ''} ${className}`.trim()}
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
  className = '',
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
      <select
        id={id}
        required={required}
        aria-invalid={Boolean(error) || undefined}
        aria-describedby={describedBy}
        className={`select ${error ? 'input-error' : ''} ${className}`.trim()}
        {...rest}
      >
        {children}
      </select>
    </Field>
  );
}
