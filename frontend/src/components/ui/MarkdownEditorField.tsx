import { useId, useRef, useState, type KeyboardEvent } from 'react';
import { useI18n } from '../../i18n/I18nContext';
import { countChars } from '../../lib/validation';
import { SafeMarkdown } from './SafeMarkdown';

type EditorTabMode = 'write' | 'preview';

export interface MarkdownEditorFieldProps {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  error?: string;
  hint?: string;
  placeholder?: string;
  required?: boolean;
  maxLength?: number;
  rows?: number;
}

export function MarkdownEditorField({
  id,
  label,
  value,
  onChange,
  error,
  hint,
  placeholder,
  required,
  maxLength,
  rows = 6,
}: MarkdownEditorFieldProps) {
  const { locale, t } = useI18n();
  const [mode, setMode] = useState<EditorTabMode>('write');
  const writeTabId = useId();
  const previewTabId = useId();
  const writeTabRef = useRef<HTMLButtonElement | null>(null);
  const previewTabRef = useRef<HTMLButtonElement | null>(null);

  const resolvedHint = hint ?? t('markdownEditor.defaultHint');

  const selectMode = (next: EditorTabMode, moveFocus = false) => {
    setMode(next);
    if (moveFocus) {
      if (next === 'write') {
        writeTabRef.current?.focus();
      } else {
        previewTabRef.current?.focus();
      }
    }
  };

  const handleTabKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      e.preventDefault();
      selectMode(mode === 'write' ? 'preview' : 'write', true);
    } else if (e.key === 'Home') {
      e.preventDefault();
      selectMode('write', true);
    } else if (e.key === 'End') {
      e.preventDefault();
      selectMode('preview', true);
    }
  };

  const charCount = countChars(value);
  const numberLocale = locale === 'en' ? 'en-GB' : 'vi-VN';
  const describedBy =
    [error ? `${id}-error` : resolvedHint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;

  return (
    <div className="field">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <label className="field-label" htmlFor={id}>
          {label}
          {required ? <span aria-hidden="true"> *</span> : null}
        </label>

        <div className="tabs" role="tablist" aria-label={t('markdownEditor.tablistAria', { label })}>
          <button
            ref={writeTabRef}
            id={writeTabId}
            type="button"
            role="tab"
            aria-selected={mode === 'write'}
            tabIndex={mode === 'write' ? 0 : -1}
            className={`tab-btn ${mode === 'write' ? 'active' : ''}`}
            onClick={() => selectMode('write')}
            onKeyDown={handleTabKeyDown}
          >
            {t('markdownEditor.writeTab')}
          </button>
          <button
            ref={previewTabRef}
            id={previewTabId}
            type="button"
            role="tab"
            aria-selected={mode === 'preview'}
            tabIndex={mode === 'preview' ? 0 : -1}
            className={`tab-btn ${mode === 'preview' ? 'active' : ''}`}
            onClick={() => selectMode('preview')}
            onKeyDown={handleTabKeyDown}
          >
            {t('markdownEditor.previewTab')}
          </button>
        </div>
      </div>

      <div role="tabpanel" aria-labelledby={writeTabId} hidden={mode !== 'write'}>
        <textarea
          id={id}
          rows={rows}
          required={required}
          maxLength={maxLength}
          placeholder={placeholder}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={describedBy}
          className={`textarea ${error ? 'input-error' : ''}`.trim()}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      </div>

      <div
        role="tabpanel"
        aria-labelledby={previewTabId}
        hidden={mode !== 'preview'}
        tabIndex={mode === 'preview' ? 0 : undefined}
      >
        <div className="markdown-preview-pane">
          {value.trim().length > 0 ? (
            <SafeMarkdown content={value} />
          ) : (
            <p className="text-sm text-subtle m-0">{t('markdownEditor.emptyPreview')}</p>
          )}
        </div>
      </div>

      <div className="flex items-center justify-between gap-2 flex-wrap">
        {error ? (
          <span id={`${id}-error`} className="field-error" role="alert">
            {error}
          </span>
        ) : resolvedHint ? (
          <span id={`${id}-hint`} className="field-hint">
            {resolvedHint}
          </span>
        ) : (
          <span />
        )}
        {typeof maxLength === 'number' ? (
          <span className="text-xs text-subtle tabular-nums">
            {t('markdownEditor.charCount', {
              count: charCount.toLocaleString(numberLocale),
              max: maxLength.toLocaleString(numberLocale),
            })}
          </span>
        ) : null}
      </div>
    </div>
  );
}
