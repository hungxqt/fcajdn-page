import { useId, useState, type KeyboardEvent } from 'react';
import { X } from 'lucide-react';
import { Button } from './Button';
import { normalizeTopicTagClient, TOPIC_TAG_MAX_LEN } from '../../lib/validation';
import type { TagSuggestionView } from '../../types/api';

const MAX_TAGS_DEFAULT = 8;

export interface TagMultiSelectProps {
  id: string;
  label: string;
  value: string[];
  onChange: (next: string[]) => void;
  suggestions?: TagSuggestionView[];
  maxTags?: number;
  hint?: string;
  error?: string;
  disabled?: boolean;
  placeholder?: string;
}

export function TagMultiSelect({
  id,
  label,
  value,
  onChange,
  suggestions = [],
  maxTags = MAX_TAGS_DEFAULT,
  hint,
  error,
  disabled = false,
  placeholder = 'Add a topic tag (e.g. aws-serverless)',
}: TagMultiSelectProps) {
  const [draft, setDraft] = useState('');
  const [localError, setLocalError] = useState<string | null>(null);
  const autoId = useId();
  const inputId = id || autoId;
  const hintId = `${inputId}-hint`;
  const errorId = `${inputId}-error`;
  const displayedError = error ?? localError ?? undefined;

  const suggestionLabels = new Map(suggestions.map((s) => [s.slug, s.label]));
  const availableSuggestions = suggestions.filter((s) => !value.includes(s.slug));

  const tryAddRaw = (rawText: string): boolean => {
    if (disabled) return false;
    const normalized = normalizeTopicTagClient(rawText);
    if (!normalized.ok) {
      setLocalError(normalized.error);
      return false;
    }
    if (!normalized.value) {
      setLocalError(null);
      return false;
    }
    if (value.includes(normalized.value)) {
      setLocalError(null);
      setDraft('');
      return true;
    }
    if (value.length >= maxTags) {
      setLocalError(`You can select at most ${maxTags} tags.`);
      return false;
    }
    setLocalError(null);
    onChange([...value, normalized.value]);
    setDraft('');
    return true;
  };

  const handleAddClick = () => {
    const parts = draft
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length === 0) {
      setDraft('');
      setLocalError(null);
      return;
    }
    const next = [...value];
    for (const part of parts) {
      const res = normalizeTopicTagClient(part);
      if (!res.ok) {
        setLocalError(res.error);
        return;
      }
      if (res.value && !next.includes(res.value)) {
        if (next.length >= maxTags) {
          setLocalError(`You can select at most ${maxTags} tags.`);
          return;
        }
        next.push(res.value);
      }
    }
    setLocalError(null);
    onChange(next);
    setDraft('');
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Enter' || event.key === ',') {
      event.preventDefault();
      handleAddClick();
    } else if (event.key === 'Backspace' && draft === '' && value.length > 0 && !disabled) {
      onChange(value.slice(0, -1));
      setLocalError(null);
    }
  };

  const handleRemove = (slug: string) => {
    if (disabled) return;
    setLocalError(null);
    onChange(value.filter((item) => item !== slug));
  };

  const describedByParts: string[] = [];
  if (hint) describedByParts.push(hintId);
  if (displayedError) describedByParts.push(errorId);

  return (
    <div className="tag-picker" data-slot="tag-multi-select">
      <div className="ui-flex ui-items-baseline ui-justify-between ui-gap-2">
        <label htmlFor={inputId} className="text-sm font-medium text-text-strong">
          {label}
        </label>
        <span className="text-xs text-text-muted">
          {value.length} / {maxTags}
        </span>
      </div>

      {value.length > 0 ? (
        <ul className="tag-picker-selected m-0 list-none p-0" aria-label={`${label} selected tags`}>
          {value.map((slug) => (
            <li key={slug}>
              <span className="tag-chip">
                <span>{suggestionLabels.get(slug) ?? slug}</span>
                <button
                  type="button"
                  className="tag-chip-remove"
                  disabled={disabled}
                  onClick={() => handleRemove(slug)}
                  aria-label={`Remove tag ${suggestionLabels.get(slug) ?? slug}`}
                >
                  <X className="size-3.5" aria-hidden="true" />
                </button>
              </span>
            </li>
          ))}
        </ul>
      ) : null}

      <div className="tag-picker-input-row">
        <div className="tag-picker-input-wrap">
          <input
            id={inputId}
            type="text"
            value={draft}
            disabled={disabled}
            maxLength={TOPIC_TAG_MAX_LEN}
            placeholder={placeholder}
            aria-invalid={displayedError ? true : undefined}
            aria-describedby={describedByParts.length > 0 ? describedByParts.join(' ') : undefined}
            className="min-h-control-md w-full rounded-md border border-solid border-border-default bg-surface-base px-3 py-2 text-sm text-text-default outline-none placeholder:text-text-subtle focus-visible:border-action-primary focus-visible:shadow-focus disabled:opacity-60"
            onChange={(event) => {
              setDraft(event.target.value);
              if (localError) setLocalError(null);
            }}
            onKeyDown={handleKeyDown}
          />
        </div>
        <Button
          type="button"
          variant="outline"
          size="md"
          disabled={disabled || !draft.trim() || value.length >= maxTags}
          onClick={handleAddClick}
        >
          Add tag
        </Button>
      </div>

      {availableSuggestions.length > 0 ? (
        <div className="tag-picker-suggestions" role="group" aria-label="Suggested AWS and cloud topics">
          {availableSuggestions.map((item) => (
            <button
              key={item.slug}
              type="button"
              className="tag-suggestion-pill"
              disabled={disabled || value.length >= maxTags}
              onClick={() => void tryAddRaw(item.slug)}
            >
              + {item.label}
            </button>
          ))}
        </div>
      ) : null}

      {hint ? (
        <p id={hintId} className="m-0 text-xs text-text-muted">
          {hint}
        </p>
      ) : null}
      {displayedError ? (
        <p id={errorId} role="alert" className="m-0 text-xs font-medium text-status-danger">
          {displayedError}
        </p>
      ) : null}
    </div>
  );
}
