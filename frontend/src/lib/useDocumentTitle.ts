import { useEffect } from 'react';

export const SITE_NAME = 'FCAJ Sharing';
export const DEFAULT_DOCUMENT_TITLE = 'FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật';
export const MAX_DOCUMENT_TITLE_SEGMENT_CHARS = 120;

let lastSpaAppliedTitle: string | null = null;

/**
 * Resets internal SPA title tracking between isolated unit tests.
 */
export function resetDocumentTitleTrackerForTest(): void {
  lastSpaAppliedTitle = null;
}

function cleanTitleSegment(raw: string): string {
  let out = '';
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if ((code >= 0x00 && code <= 0x1f) || code === 0x7f) {
      out += ' ';
    } else {
      out += raw[i];
    }
  }
  return out.replace(/\s+/g, ' ').trim();
}

function truncateCharsWithEllipsis(text: string, maxChars: number): string {
  const codePoints = Array.from(text);
  if (codePoints.length <= maxChars) {
    return text;
  }
  return `${codePoints.slice(0, maxChars - 1).join('').trimEnd()}…`;
}

/**
 * Sanitizes, normalizes whitespace, caps dynamic segments at 120 Unicode codepoints,
 * and appends the canonical `" — FCAJ Sharing"` suffix (falling back to `DEFAULT_DOCUMENT_TITLE`
 * when empty or null/undefined).
 */
export function formatDocumentTitle(pageTitle: string | null | undefined): string {
  if (!pageTitle) {
    return DEFAULT_DOCUMENT_TITLE;
  }
  const cleaned = cleanTitleSegment(pageTitle);
  if (!cleaned) {
    return DEFAULT_DOCUMENT_TITLE;
  }
  const capped = truncateCharsWithEllipsis(cleaned, MAX_DOCUMENT_TITLE_SEGMENT_CHARS);
  return `${capped} — ${SITE_NAME}`;
}

export interface UseDocumentTitleOptions {
  /**
   * When true and `pageTitle` is null/undefined (loading), preserves a server-enriched
   * `<title>` on initial cold load while immediately updating stale prior-route titles
   * during client-side SPA transitions.
   */
  preserveInitialServerTitleWhileLoading?: boolean;
  /**
   * Page-specific loading/fallback title used whenever `pageTitle` is null/undefined
   * and no cold server-enriched title should be preserved.
   */
  fallbackTitle?: string;
}

/**
 * Updates the single canonical `<title>` via `document.title` (WCAG 2.4.2 Page Titled),
 * avoiding React 19 JSX `<title>` duplicate-tag hoisting issues.
 */
export function useDocumentTitle(
  pageTitle: string | null | undefined,
  options?: UseDocumentTitleOptions,
): void {
  const preserveInitial = Boolean(options?.preserveInitialServerTitleWhileLoading);
  const fallbackTitle = options?.fallbackTitle;

  useEffect(() => {
    if (typeof document === 'undefined') {
      return;
    }

    const cleanRequested = pageTitle != null ? cleanTitleSegment(pageTitle) : '';
    if (cleanRequested) {
      const nextTitle = formatDocumentTitle(cleanRequested);
      document.title = nextTitle;
      lastSpaAppliedTitle = document.title;
      return;
    }

    if (preserveInitial) {
      const currentTitle = cleanTitleSegment(document.title);
      const isColdServerEnriched =
        currentTitle !== '' &&
        currentTitle !== DEFAULT_DOCUMENT_TITLE &&
        currentTitle !== 'FCAJ DN' &&
        currentTitle !== lastSpaAppliedTitle;
      if (isColdServerEnriched) {
        return;
      }
    }

    const nextFallback = formatDocumentTitle(fallbackTitle);
    document.title = nextFallback;
    lastSpaAppliedTitle = document.title;
  }, [pageTitle, preserveInitial, fallbackTitle]);
}
