import { useLayoutEffect, useRef, useState, type ChangeEvent, type ClipboardEvent, type InputHTMLAttributes } from 'react';
import { cn } from '@/lib/utils';
import { Input } from './Input';
import { Toggle } from './Toggle';

/**
 * A native date picker and a 12-hour time field with an AM/PM control.
 * Complete values use the datetime-local format (YYYY-MM-DDTHH:mm, 24-hour).
 * Empty time starts without a period. The first digit defaults to AM unless the user
 * already chose a period. Incomplete edits emit only the date and T for form validation.
 */
type DateTimeInputProps = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'value'> & {
  id: string;
  value?: string;
};

type Period = 'AM' | 'PM';
type TimeParts = { time: string; period?: Period };
type DateTimeParts = TimeParts & { date: string };

const TIME_RE = /^(0?[1-9]|1[0-2]):([0-5]\d)$/;
const CLOCK_RE = /^(\d{1,2})\s*[:.]\s*(\d{2})(?:\s*([ap])m?)?$/i;

function clockTime(hour: number, minutes: string): Required<TimeParts> {
  const shownHour = String(hour % 12 || 12).padStart(2, '0');
  return { time: shownHour + ':' + minutes, period: hour < 12 ? 'AM' : 'PM' };
}

function splitValue(value: string | undefined): DateTimeParts {
  const match = /^(\d{4}-\d{2}-\d{2})(?:T([01]\d|2[0-3]):([0-5]\d))?/.exec(value ?? '');
  if (!match) return { date: '', time: '' };
  const [, date, hour, minutes] = match;
  return { date, ...(hour === undefined ? { time: '' } : clockTime(Number(hour), minutes)) };
}

function normalizeTime(raw: string, period?: Period): TimeParts | undefined {
  const match = CLOCK_RE.exec(raw);
  if (!match) return undefined;
  const [, hours, minutes, suffix] = match;
  const hour = Number(hours);
  if (hour > 23 || Number(minutes) > 59) return undefined;
  if (hour === 0 || hour > 12) return clockTime(hour, minutes);
  return {
    time: hours.padStart(2, '0') + ':' + minutes,
    period: suffix ? (suffix.toLowerCase() === 'a' ? 'AM' : 'PM') : period ?? 'AM',
  };
}

/** Keep partial edits visible and add the separator as soon as minutes begin. */
function formatTime(raw: string): string {
  const cleaned = raw.replace(/[^\d:.]/g, '').replace(/^[:.]+/, '');
  const digits = cleaned.replace(/\D/g, '');
  if (!digits) return '';

  const separator = cleaned.search(/[:.]/);
  if (separator >= 0 && separator <= 2) {
    const minutes = cleaned.slice(separator + 1).replace(/\D/g, '').slice(0, 2);
    return cleaned.slice(0, separator) + ':' + minutes;
  }
  if (/^[2-9]/.test(digits)) return '0' + digits[0] + ':' + digits.slice(1, 3);
  if (digits.length <= 2) return digits;
  return digits.slice(0, 2) + ':' + digits.slice(2, 4);
}

function caretAfterFormatting(raw: string, formatted: string, caret: number): number {
  if (raw === formatted) return caret;
  if (caret === raw.length) return formatted.length;

  const digitsToRight = raw.slice(caret).replace(/\D/g, '').length;
  const digits = [...formatted.matchAll(/\d/g)];
  const nextCaret = digits[Math.max(0, digits.length - digitsToRight)]?.index ?? formatted.length;
  // Leave the caret on its original side of the separator.
  const beforeSeparator = formatted[nextCaret - 1] === ':' && !/[:.]$/.test(raw.slice(0, caret));
  return beforeSeparator ? nextCaret - 1 : nextCaret;
}

function combine({ date, time, period }: DateTimeParts): string {
  if (!date && !time) return '';
  const match = TIME_RE.exec(time);
  if (!date || !match || !period) return date + 'T';
  const hour = Number(match[1]) % 12 + (period === 'PM' ? 12 : 0);
  return date + 'T' + String(hour).padStart(2, '0') + ':' + match[2];
}

export function DateTimeInput({
  id,
  value,
  onChange,
  onBlur,
  min,
  max,
  disabled,
  readOnly,
  required,
  className,
  'aria-invalid': ariaInvalid,
  'aria-describedby': ariaDescribedBy,
  ...rest
}: DateTimeInputProps) {
  const [parts, setParts] = useState(() => splitValue(value));
  const [lastValue, setLastValue] = useState(value);
  const [showIncompleteError, setShowIncompleteError] = useState(false);
  const timeInput = useRef<HTMLInputElement>(null);
  const pendingCaret = useRef<number | null>(null);
  const autoTwo = useRef(false);
  // A parent can load or reset the value. Echoes of local edits preserve the draft.
  if (value !== lastValue) {
    setLastValue(value);
    if (value !== combine(parts)) {
      setParts(splitValue(value));
      setShowIncompleteError(false);
    }
  }

  useLayoutEffect(() => {
    if (pendingCaret.current === null) return;
    timeInput.current?.setSelectionRange(pendingCaret.current, pendingCaret.current);
    pendingCaret.current = null;
  }, [parts]);

  const emit = (nextParts: DateTimeParts) => {
    setParts(nextParts);
    const next = combine(nextParts);
    if (next !== combine(parts)) {
      onChange?.({ target: { value: next }, currentTarget: { value: next } } as ChangeEvent<HTMLInputElement>);
    }
  };

  const choosePeriod = (period: Period) => {
    if (period !== parts.period) emit({ ...parts, period });
  };

  const changeTime = (event: ChangeEvent<HTMLInputElement>) => {
    const input = event.currentTarget;
    const raw = input.value;
    const caret = input.selectionStart ?? raw.length;
    const removedSeparator = parts.time === raw.slice(0, caret) + ':' + raw.slice(caret);
    let time = formatTime(raw);

    // A leading 2 expands to 02:. An explicit separator after the next digit
    // disambiguates a 24-hour entry such as 23:45 from a 12-hour entry such as 2:34.
    if (autoTwo.current && /^02:\d[:.]$/.test(raw) && caret === raw.length) {
      time = '2' + raw[3] + ':';
    }
    autoTwo.current = raw === '2' || (autoTwo.current && /^02:\d$/.test(raw) && caret === raw.length);

    if (removedSeparator) {
      // If minutes remain, step over the separator so another deletion can reach a digit.
      const deletedForward = (event.nativeEvent as InputEvent).inputType === 'deleteContentForward';
      time = caret === raw.length ? raw : parts.time;
      pendingCaret.current = caret + (deletedForward && caret < raw.length ? 1 : 0);
    } else {
      pendingCaret.current = caretAfterFormatting(raw, time, caret);
    }
    setShowIncompleteError(false);
    emit({ ...parts, time, period: time ? parts.period ?? 'AM' : undefined });
  };

  const pasteTime = (event: ClipboardEvent<HTMLInputElement>) => {
    const input = event.currentTarget;
    autoTwo.current = false;
    if (input.selectionStart !== 0 || input.selectionEnd !== input.value.length) return;
    const pasted = event.clipboardData.getData('text').trim();
    // Three digits pasted as a whole value mean HMM. During typing they may be HHm.
    const clock = /^\d{3,4}$/.test(pasted) ? pasted.slice(0, -2) + ':' + pasted.slice(-2) : pasted;
    const normalized = normalizeTime(clock, parts.period);
    if (!normalized && !CLOCK_RE.test(clock)) return;
    const next = normalized ?? { time: formatTime(clock), period: parts.period ?? 'AM' };
    event.preventDefault();
    pendingCaret.current = next.time.length;
    setShowIncompleteError(false);
    emit({ ...parts, ...next });
  };

  const [hours, minutes = ''] = parts.time.split(':');
  const periodHint = hours === '12' && parts.period
    ? parts.period === 'AM' ? '12 AM = start of day (00:00)' : '12 PM = noon (12:00)'
    : undefined;
  const periodHintId = periodHint && id + '-period-hint';
  const impossibleTime = hours === '00' || (hours === '0' && parts.time.includes(':')) || Number(hours) > 12 || /^[6-9]/.test(minutes);
  const incompleteTime = showIncompleteError && Boolean(parts.time) && !TIME_RE.test(parts.time);

  const dateBound = (bound: InputHTMLAttributes<HTMLInputElement>['min']) =>
    typeof bound === 'string' ? bound.slice(0, 10) : undefined;

  return (
    <div className="@container/date-time min-w-0" data-slot="date-time">
      {/* A single row needs up to 356px at the default text size, including both 8px gaps. */}
      <div className="grid grid-cols-1 items-center ui-gap-2 @min-[26rem]/date-time:grid-cols-[minmax(0,1fr)_auto]">
        <Input
          {...rest}
          id={id}
          type="date"
          value={parts.date}
          min={dateBound(min)}
          max={dateBound(max)}
          disabled={disabled}
          readOnly={readOnly}
          required={required}
          aria-invalid={ariaInvalid}
          aria-describedby={ariaDescribedBy}
          className={cn('min-w-0', className)}
          onChange={(event) => emit({ ...parts, date: event.target.value })}
          onBlur={onBlur}
        />
        <div className="flex min-w-0 items-center ui-gap-2">
          <Input
            ref={timeInput}
            id={id + '-time'}
            type="text"
            inputMode="numeric"
            autoComplete="off"
            placeholder="hh:mm"
            value={parts.time}
            disabled={disabled}
            readOnly={readOnly}
            required={required}
            aria-label="Time (hh:mm)"
            aria-invalid={impossibleTime || incompleteTime || ariaInvalid}
            aria-describedby={[ariaDescribedBy, periodHintId].filter(Boolean).join(' ') || undefined}
            className="w-[calc(5ch+2*var(--spacing-4)+var(--spacing-2))] shrink-0 font-mono tabular-nums"
            onChange={changeTime}
            onPaste={readOnly ? undefined : pasteTime}
            onKeyDown={(event) => {
              if (event.ctrlKey || event.altKey || event.metaKey || readOnly || event.nativeEvent.isComposing) return;
              const key = event.key.toLowerCase();
              if (key === 'a' || key === 'p') {
                event.preventDefault();
                choosePeriod(key === 'a' ? 'AM' : 'PM');
              }
            }}
            onBlur={(event) => {
              autoTwo.current = false;
              setShowIncompleteError(true);
              const normalized = normalizeTime(parts.time, parts.period);
              if (normalized && (normalized.time !== parts.time || normalized.period !== parts.period)) {
                emit({ ...parts, ...normalized });
              }
              onBlur?.(event);
            }}
          />
          <div
            role="group"
            aria-label="AM or PM"
            aria-describedby={periodHintId}
            className="flex shrink-0 rounded-lg bg-surface-muted shadow-ring"
          >
            {(['AM', 'PM'] as const).map((period) => (
              <Toggle
                key={period}
                pressed={parts.period === period}
                disabled={disabled || readOnly}
                className="relative min-h-control-lg w-control-lg shrink-0 px-0 focus-visible:z-10 data-[state=on]:font-semibold"
                onClick={() => choosePeriod(period)}
              >
                {period}
              </Toggle>
            ))}
          </div>
        </div>
      </div>
      {periodHint ? (
        <p id={periodHintId} className="ui-m-0 pt-1 ui-text-xs text-text-subtle">{periodHint}</p>
      ) : null}
    </div>
  );
}
