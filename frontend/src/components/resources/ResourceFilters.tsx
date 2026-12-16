import type { FormEvent } from 'react';
import { RotateCcw, Search, Star } from 'lucide-react';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Input } from '../ui/Input';
import { NativeSelect } from '../ui/NativeSelect';
import type { ResourceSortOption } from '../../lib/resourcesApi';
import type { ResourceFacetsView, ResourceKind } from '../../types/api';

const KIND_OPTIONS: Array<{ value: '' | ResourceKind; label: string }> = [
  { value: '', label: 'All' },
  { value: 'slide', label: 'Slides' },
  { value: 'recording', label: 'Recordings' },
  { value: 'repo', label: 'Code repos' },
  { value: 'recap', label: 'Recaps' },
  { value: 'photo_album', label: 'Photos' },
  { value: 'guide', label: 'Guides' },
  { value: 'external_link', label: 'Links' },
];

export interface ResourceFiltersProps {
  searchDraft: string;
  searchError: string | null;
  kind: string;
  tag: string;
  seriesId: string;
  featuredOnly: boolean;
  sort: ResourceSortOption;
  facets: ResourceFacetsView | null;
  hasActiveFilters: boolean;
  onSearchDraftChange: (value: string) => void;
  onSubmitSearch: (e: FormEvent) => void;
  onKindChange: (nextKind: string) => void;
  onTagChange: (nextTag: string) => void;
  onSeriesChange: (nextSeriesId: string) => void;
  onFeaturedChange: (nextFeatured: boolean) => void;
  onSortChange: (nextSort: ResourceSortOption) => void;
  onResetFilters: () => void;
}

export function ResourceFilters({
  searchDraft,
  searchError,
  kind,
  tag,
  seriesId,
  featuredOnly,
  sort,
  facets,
  hasActiveFilters,
  onSearchDraftChange,
  onSubmitSearch,
  onKindChange,
  onTagChange,
  onSeriesChange,
  onFeaturedChange,
  onSortChange,
  onResetFilters,
}: ResourceFiltersProps) {
  const kindCounts = new Map((facets?.kinds ?? []).map((k) => [k.kind, k.count]));
  const tagOptions = facets?.tags ?? [];
  const hasSelectedTagInFacets = !tag || tagOptions.some((t) => t.tag === tag);

  return (
    <Card compact className="ui-flex flex-col gap-4">
      <form
        onSubmit={onSubmitSearch}
        className="ui-flex flex-wrap items-start gap-2"
        role="search"
        aria-label="Resource search"
      >
        <div className="min-w-0 flex-1 basis-60">
          <label htmlFor="resource-search-input" className="sr-only">
            Search resources
          </label>
          <Input
            id="resource-search-input"
            type="search"
            value={searchDraft}
            maxLength={100}
            onChange={(e) => onSearchDraftChange(e.target.value)}
            placeholder="Search guides, talks, and speakers"
            aria-invalid={searchError ? 'true' : undefined}
            aria-describedby={searchError ? 'resource-search-error' : undefined}
          />
          {searchError ? (
            <p id="resource-search-error" className="ui-m-0 mt-1 text-xs text-danger-text">
              {searchError}
            </p>
          ) : null}
        </div>
        <Button type="submit" variant="primary" size="md">
          <Search size={15} aria-hidden="true" />
          Search
        </Button>
        <Button type="button" variant="outline" size="md" disabled={!hasActiveFilters} onClick={onResetFilters}>
          <RotateCcw size={14} aria-hidden="true" />
          Reset filters
        </Button>
      </form>

      <div
        role="group"
        aria-label="Filter by resource kind"
        className="ui-flex flex-wrap items-center gap-2 p-1"
      >
        {KIND_OPTIONS.map((option) => {
          const isSelected = kind === option.value;
          const count = option.value ? kindCounts.get(option.value) : undefined;
          return (
            <button
              key={option.label}
              type="button"
              aria-pressed={isSelected}
              onClick={() => onKindChange(option.value)}
              className="ui-inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-1.5 text-xs font-medium text-text-default transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus aria-pressed:border-action-primary aria-pressed:bg-action-primary aria-pressed:text-text-inverse! aria-pressed:hover:bg-action-primary-hover motion-reduce:transition-none"
            >
              <span>{option.label}</span>
              {typeof count === 'number' ? (
                <span className="tabular-nums opacity-75">({count})</span>
              ) : null}
            </button>
          );
        })}
      </div>

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <div className="ui-flex flex-col gap-1">
          <label htmlFor="resource-tag-filter" className="text-xs font-medium text-text-muted">
            AWS topic / service tag
          </label>
          <NativeSelect
            id="resource-tag-filter"
            value={tag}
            onChange={(e) => onTagChange(e.target.value)}
          >
            <option value="">All tags</option>
            {!hasSelectedTagInFacets ? (
              <option value={tag}>{tag}</option>
            ) : null}
            {tagOptions.map((item) => (
              <option key={item.tag} value={item.tag}>
                {item.label} ({item.count})
              </option>
            ))}
          </NativeSelect>
        </div>

        <div className="ui-flex flex-col gap-1">
          <label htmlFor="resource-series-filter" className="text-xs font-medium text-text-muted">
            Event series
          </label>
          <NativeSelect
            id="resource-series-filter"
            value={seriesId}
            onChange={(e) => onSeriesChange(e.target.value)}
          >
            <option value="">All series</option>
            {(facets?.series ?? []).map((item) => (
              <option key={item.id} value={item.id}>
                {item.title} ({item.count})
              </option>
            ))}
          </NativeSelect>
        </div>

        <div className="ui-flex flex-col gap-1">
          <label htmlFor="resource-sort-select" className="text-xs font-medium text-text-muted">
            Sort by
          </label>
          <NativeSelect
            id="resource-sort-select"
            value={sort}
            onChange={(e) => onSortChange(e.target.value as ResourceSortOption)}
          >
            <option value="featured">Featured &amp; newest</option>
            <option value="recent">Most recent</option>
            <option value="popular">Most popular</option>
          </NativeSelect>
        </div>

        <div className="ui-flex items-end">
          <button
            type="button"
            aria-pressed={featuredOnly}
            onClick={() => onFeaturedChange(!featuredOnly)}
            className="ui-inline-flex min-h-control-md w-full cursor-pointer items-center justify-center gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default transition-colors hover:border-border-default focus-visible:outline-none focus-visible:shadow-focus aria-pressed:border-action-primary aria-pressed:bg-action-primary aria-pressed:text-text-inverse! aria-pressed:hover:bg-action-primary-hover motion-reduce:transition-none"
          >
            <Star size={14} aria-hidden="true" />
            Featured picks only
          </button>
        </div>
      </div>
    </Card>
  );
}
