import { useState, type InputHTMLAttributes } from 'react';
import { Eye, EyeOff } from 'lucide-react';
import { Field } from './FormFields';
import { Input } from './Input';

interface PasswordFieldProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'type'> {
  id: string;
  label: string;
  error?: string;
  hint?: string;
}

/**
 * Password input with a show/hide button provided by the app (not every browser offers one).
 * The button keeps one accessible name per field and reports its state with `aria-pressed`.
 */
export function PasswordField({
  id,
  label,
  error,
  hint,
  required,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: PasswordFieldProps) {
  const [visible, setVisible] = useState(false);
  const describedBy =
    [ariaDescribedBy, error ? `${id}-error` : hint ? `${id}-hint` : undefined].filter(Boolean).join(' ') ||
    undefined;
  const Icon = visible ? EyeOff : Eye;

  return (
    <Field id={id} label={label} error={error} hint={hint} required={required}>
      <div className="relative" data-slot="password-field">
        <Input
          id={id}
          type={visible ? 'text' : 'password'}
          required={required}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={describedBy}
          className="pr-ext-48"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          {...rest}
        />
        <button
          type="button"
          aria-label={`Show ${label.toLowerCase()}`}
          aria-pressed={visible}
          aria-controls={id}
          onClick={() => setVisible((value) => !value)}
          className="absolute inset-y-0 right-0 ui-m-0 ui-inline-flex w-ext-48 box-border ui-items-center ui-justify-center rounded-md border-0 bg-transparent p-0 text-text-muted outline-hidden transition-colors duration-instant hover:text-text-strong focus-visible:shadow-focus motion-reduce:transition-none"
        >
          <Icon className="size-ext-16" aria-hidden="true" />
        </button>
      </div>
    </Field>
  );
}
