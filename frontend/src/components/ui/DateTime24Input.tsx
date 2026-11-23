import { useState, type ChangeEvent, type InputHTMLAttributes } from 'react';
import { Input } from './Input';

/**
 * Drop-in replacement for `<input type="datetime-local">` that always shows a 24-hour clock.
 * The native control follows the OS locale (often 12-hour AM/PM), so the value is split into a
 * date picker and an `HH:mm` text field. The value in and out keeps the `datetime-local` shape
 * (`YYYY-MM-DDTHH:mm`), so callers that read `e.target.value` need no change. A half-filled
 * value is passed through as-is so the caller's own parsing reports it as invalid.
 */
type DateTime24InputProps = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'value'> & {
  id: string;
  value?: string;
};

const TIME_RE = /^([01]?\d|2[0-3]):?([0-5]\d)$/;

function splitValue(value: string | undefined): { date: string; time: string } {
  const match = /^(\d{4}-\d{2}-\d{2})T(\d{2}):(\d{2})/.exec(value ?? '');
  return match ? { date: match[1], time: `${match[2]}:${match[3]}` } : { date: '', time: '' };
}

/** `930` / `0930` / `9:30` -> `09:30`; anything else stays as typed. */
function normalizeTime(raw: string): string {
  const match = TIME_RE.exec(raw.trim());
  return match ? `${match[1].padStart(2, '0')}:${match[2]}` : raw.trim();
}

function combine(date: string, time: string): string {
  if (!date && !time) return '';
  const normalized = normalizeTime(time);
  return TIME_RE.test(normalized) && date ? `${date}T${normalized}` : `${date}T${time}`;
}

export function DateTime24Input({
  id,
  value,
  onChange,
  onBlur,
  min,
  max,
  disabled,
  required,
  className,
  'aria-invalid': ariaInvalid,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: DateTime24InputProps) {
  const [parts, setParts] = useState(() => splitValue(value));
  const [lastValue, setLastValue] = useState(value);
  // Follow a new value from the parent (load, reset) without clobbering what is being typed.
  if (value !== lastValue) {
    setLastValue(value);
    if (value !== combine(parts.date, parts.time)) setParts(splitValue(value));
  }

  const emit = (date: string, time: string) => {
    setParts({ date, time });
    const next = combine(date, time);
    setLastValue(next);
    onChange?.({ target: { value: next }, currentTarget: { value: next } } as ChangeEvent<HTMLInputElement>);
  };

  const dateBound = (bound: InputHTMLAttributes<HTMLInputElement>['min']) =>
    typeof bound === 'string' ? bound.slice(0, 10) : undefined;

  return (
    <div className="grid grid-cols-[minmax(0,1fr)_var(--spacing-ext-188)] gap-2" data-slot="datetime24">
      <Input
        {...rest}
        id={id}
        type="date"
        value={parts.date}
        min={dateBound(min)}
        max={dateBound(max)}
        disabled={disabled}
        required={required}
        aria-invalid={ariaInvalid}
        aria-describedby={ariaDescribedBy}
        className={className}
        onChange={(e) => emit(e.target.value, parts.time)}
        onBlur={onBlur}
      />
      <Input
        id={`${id}-time`}
        type="text"
        inputMode="numeric"
        autoComplete="off"
        placeholder="HH:mm"
        maxLength={5}
        value={parts.time}
        disabled={disabled}
        required={required}
        aria-label="Time (24-hour, HH:mm)"
        aria-invalid={ariaInvalid}
        aria-describedby={ariaDescribedBy}
        className="font-mono tabular-nums"
        onChange={(e) => emit(parts.date, e.target.value)}
        onBlur={(e) => {
          const normalized = normalizeTime(parts.time);
          if (normalized !== parts.time) emit(parts.date, normalized);
          onBlur?.(e);
        }}
      />
    </div>
  );
}
