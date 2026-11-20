import { useId, useRef, useState, type KeyboardEvent } from 'react';
import { countChars } from '../../lib/validation';
import { SafeMarkdown } from './SafeMarkdown';
import { Button } from './Button';
import { Label } from './Label';
import { Textarea } from './Textarea';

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

const DEFAULT_MARKDOWN_HINT =
  'Hỗ trợ Markdown cơ bản (**in đậm**, *in nghiêng*, danh sách, liên kết https://) — không hỗ trợ HTML hoặc chèn ảnh trực tiếp.';

export function MarkdownEditorField({
  id,
  label,
  value,
  onChange,
  error,
  hint = DEFAULT_MARKDOWN_HINT,
  placeholder,
  required,
  maxLength,
  rows = 6,
}: MarkdownEditorFieldProps) {
  const [mode, setMode] = useState<EditorTabMode>('write');
  const writeTabId = useId();
  const previewTabId = useId();
  const writeTabRef = useRef<HTMLButtonElement | null>(null);
  const previewTabRef = useRef<HTMLButtonElement | null>(null);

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
  const describedBy =
    [error ? `${id}-error` : hint ? `${id}-hint` : undefined]
      .filter(Boolean)
      .join(' ') || undefined;

  return (
    <div className="flex! flex-col! gap-1!">
      <div className="flex! items-center! justify-between! gap-3! flex-wrap!">
        <Label htmlFor={id}>
          {label}
          {required ? <span aria-hidden="true"> *</span> : null}
        </Label>

        <div className="tabs" role="tablist" aria-label={`Chế độ soạn thảo ${label}`}>
          <Button
            variant="secondary"
            size="sm"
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
            Soạn thảo
          </Button>
          <Button
            variant="secondary"
            size="sm"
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
            Xem trước
          </Button>
        </div>
      </div>

      <div role="tabpanel" aria-labelledby={writeTabId} hidden={mode !== 'write'}>
        <Textarea
          id={id}
          rows={rows}
          required={required}
          maxLength={maxLength}
          placeholder={placeholder}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={describedBy}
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
            <p className="text-sm text-subtle m-0">Chưa có nội dung để xem trước.</p>
          )}
        </div>
      </div>

      <div className="flex! items-center! justify-between! gap-2! flex-wrap!">
        {error ? (
          <span id={`${id}-error`} className="field-error" role="alert">
            {error}
          </span>
        ) : hint ? (
          <span id={`${id}-hint`} className="field-hint">
            {hint}
          </span>
        ) : (
          <span />
        )}
        {typeof maxLength === 'number' ? (
          <span className="text-xs text-subtle tabular-nums">
            {charCount.toLocaleString('vi-VN')}/{maxLength.toLocaleString('vi-VN')} ký tự
          </span>
        ) : null}
      </div>
    </div>
  );
}
