import { useEffect, useId, useState } from 'react';
import { Search, X } from 'lucide-react';
import { Button } from '../../ui/Button';
import { ApiError } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { hasMinSearchTermLength } from '../../../lib/search';

export interface SearchableEntityPickerProps<T extends { id: string; }> {
  id: string;
  label: string;
  searchPlaceholder: string;
  emptyHint: string;
  selected: T | null;
  onSelect: (item: T | null) => void;
  fetchItems: (query: string | undefined, signal: AbortSignal) => Promise<T[]>;
  renderTitle: (item: T) => string;
  renderSubtitle: (item: T) => string;
  required?: boolean;
  error?: string;
  inputRef?: React.RefObject<HTMLInputElement | null>;
}

export function SearchableEntityPicker<T extends { id: string; }>({
  id,
  label,
  searchPlaceholder,
  emptyHint,
  selected,
  onSelect,
  fetchItems,
  renderTitle,
  renderSubtitle,
  required,
  error,
  inputRef,
}: SearchableEntityPickerProps<T>) {
  const [queryText, setQueryText] = useState('');
  const [results, setResults] = useState<T[]>([]);
  const [searching, setSearching] = useState(false);
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const listboxId = useId();

  useEffect(() => {
    if (selected || !dropdownOpen) return;
    const trimmed = queryText.trim();
    if (trimmed.length > 0 && !hasMinSearchTermLength(trimmed)) {
      return;
    }

    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setSearching(true);
      setSearchError(null);
      fetchItems(trimmed.length > 0 ? trimmed : undefined, controller.signal)
        .then((items) => {
          if (!controller.signal.aborted) {
            setResults(items);
          }
        })
        .catch((err) => {
          if (err instanceof ApiError && err.status === 0) return;
          if (!controller.signal.aborted) {
            setSearchError(getFriendlyErrorMessage(err));
          }
        })
        .finally(() => {
          if (!controller.signal.aborted) {
            setSearching(false);
          }
        });
    }, 220);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [dropdownOpen, fetchItems, queryText, selected]);

  const trimmedLen = queryText.trim().length;

  return (
    <div className="field">
      <label className="field-label" htmlFor={id}>
        {label}
        {required ? <span aria-hidden="true"> *</span> : null}
      </label>

      {selected ? (
        <div className="invariant-row">
          <div>
            <div className="font-semibold text-sm">{renderTitle(selected)}</div>
            <div className="text-xs text-subtle">{renderSubtitle(selected)}</div>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              onSelect(null);
              setDropdownOpen(true);
            }}
          >
            <X size={13} aria-hidden="true" />
            Change selection
          </Button>
        </div>
      ) : (
        <div>
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              ref={inputRef}
              id={id}
              type="search"
              className={`input input-with-search-icon ${error ? 'input-error' : ''}`.trim()}
              placeholder={searchPlaceholder}
              value={queryText}
              aria-invalid={Boolean(error) || undefined}
              aria-describedby={error ? `${id}-error` : undefined}
              onFocus={() => setDropdownOpen(true)}
              onChange={(e) => {
                setQueryText(e.target.value);
                setDropdownOpen(true);
              }}
            />
          </div>

          {dropdownOpen ? (
            <div
              id={listboxId}
              className="picker-dropdown"
              role="listbox"
              aria-label={`Results for ${label.toLowerCase()}`}
            >
              {trimmedLen > 0 && trimmedLen < 2 ? (
                <div className="p-3 text-xs text-subtle">
                  Enter at least 2 characters to narrow the results.
                </div>
              ) : searching ? (
                <div className="p-3 text-xs text-subtle">Searching...</div>
              ) : searchError ? (
                <div className="p-3 text-xs text-destructive">{searchError}</div>
              ) : results.length === 0 ? (
                <div className="p-3 text-xs text-subtle">{emptyHint}</div>
              ) : (
                results.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    role="option"
                    aria-selected={false}
                    className="picker-option"
                    onClick={() => {
                      onSelect(item);
                      setQueryText('');
                      setDropdownOpen(false);
                    }}
                  >
                    <span className="text-sm font-medium">{renderTitle(item)}</span>
                    <span className="text-xs text-subtle">{renderSubtitle(item)}</span>
                  </button>
                ))
              )}
            </div>
          ) : null}
        </div>
      )}

      {error ? (
        <span id={`${id}-error`} className="field-error" role="alert">
          {error}
        </span>
      ) : null}
    </div>
  );
}
