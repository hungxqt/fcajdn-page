import { useId, useRef, type KeyboardEvent } from 'react';
import { Star } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import '../../styles/feedback.css';

const STAR_VALUES = [1, 2, 3, 4, 5] as const;

export interface StarRatingInputProps {
  legend: string;
  value: number | null;
  onChange: (rating: number) => void;
  name?: string;
  disabled?: boolean;
  error?: string;
}

export function StarRatingInput({
  legend,
  value,
  onChange,
  name,
  disabled = false,
  error,
}: StarRatingInputProps) {
  const { t } = useI18n();
  const autoId = useId();
  const groupName = name ?? `star-rating-${autoId}`;
  const inputRefs = useRef<Array<HTMLInputElement | null>>([]);

  const handleKeyDown = (e: KeyboardEvent<HTMLInputElement>, currentIndex: number) => {
    if (disabled) return;
    let nextIndex: number | null = null;
    if (e.key === 'ArrowRight' || e.key === 'ArrowUp') {
      nextIndex = (currentIndex + 1) % STAR_VALUES.length;
    } else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') {
      nextIndex = (currentIndex - 1 + STAR_VALUES.length) % STAR_VALUES.length;
    }
    if (nextIndex !== null) {
      e.preventDefault();
      const nextRating = STAR_VALUES[nextIndex];
      onChange(nextRating);
      inputRefs.current[nextIndex]?.focus();
    }
  };

  return (
    <fieldset className="star-rating-fieldset" disabled={disabled}>
      <legend className="star-rating-legend">{legend}</legend>
      <div className="star-rating-row">
        <div className="star-rating-options">
          {STAR_VALUES.map((star, idx) => {
            const isSelected = value === star;
            const isFilled = value !== null && star <= value;
            return (
              <label
                key={star}
                className={`star-rating-option ${isSelected ? 'selected' : ''} ${
                  isFilled ? 'filled' : ''
                } ${disabled ? 'disabled' : ''}`.trim()}
              >
                <input
                  ref={(el) => {
                    inputRefs.current[idx] = el;
                  }}
                  type="radio"
                  className="sr-only"
                  name={groupName}
                  value={star}
                  checked={isSelected}
                  disabled={disabled}
                  onChange={() => onChange(star)}
                  onKeyDown={(e) => handleKeyDown(e, idx)}
                />
                <Star
                  size={15}
                  className={`star-rating-icon ${
                    isFilled ? 'star-icon-filled' : 'star-icon-empty'
                  }`}
                  aria-hidden="true"
                />
                <span className="tabular-nums">
                  {t('me.feedbackUi.starOptionLabel', { star })}
                </span>
              </label>
            );
          })}
        </div>
        <span className="star-rating-status tabular-nums" aria-live="polite">
          {value !== null
            ? t('me.feedbackUi.starSelectedStatus', { value })
            : t('me.feedbackUi.starUnselectedStatus')}
        </span>
      </div>
      {error ? (
        <span className="field-error" role="alert">
          {error}
        </span>
      ) : null}
    </fieldset>
  );
}
