/// <reference types="vite/client" />
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { cleanup, render } from '@testing-library/react';
import indexHtml from '../../index.html?raw';
import {
  DEFAULT_DOCUMENT_TITLE,
  formatDocumentTitle,
  MAX_DOCUMENT_TITLE_SEGMENT_CHARS,
  resetDocumentTitleTrackerForTest,
  useDocumentTitle,
} from './useDocumentTitle';

function TitleHarness({
  title,
  preserveInitial = false,
  fallbackTitle,
}: {
  title: string | null | undefined;
  preserveInitial?: boolean;
  fallbackTitle?: string;
}) {
  useDocumentTitle(title, {
    preserveInitialServerTitleWhileLoading: preserveInitial,
    fallbackTitle,
  });
  return <div>{title ?? fallbackTitle ?? 'default'}</div>;
}

describe('useDocumentTitle & frontend/index.html defaults', () => {
  beforeEach(() => {
    resetDocumentTitleTrackerForTest();
    document.title = DEFAULT_DOCUMENT_TITLE;
  });

  afterEach(() => {
    cleanup();
  });

  it('formats page titles, strips control chars, and truncates >120 chars cleanly', () => {
    expect(formatDocumentTitle('Browse events')).toBe('Browse events — FCAJ Da Nang');
    expect(formatDocumentTitle(null)).toBe(DEFAULT_DOCUMENT_TITLE);
    expect(formatDocumentTitle('   \n\t  ')).toBe(DEFAULT_DOCUMENT_TITLE);
    expect(formatDocumentTitle('Special\u0000\r\n\t Event\u001b')).toBe(
      'Special Event — FCAJ Da Nang',
    );

    const longTitle = 'Distributed systems architecture workshop '.repeat(5).trim();
    const formatted = formatDocumentTitle(longTitle);
    const segment = formatted.replace(/ — FCAJ Da Nang$/, '');
    expect(Array.from(segment).length).toBeLessThanOrEqual(MAX_DOCUMENT_TITLE_SEGMENT_CHARS);
    expect(segment.endsWith('…')).toBe(true);
    expect(formatted.endsWith(' — FCAJ Da Nang')).toBe(true);
  });

  it('preserves initial server-injected <title> while loading on cold load, then updates cleanly', () => {
    document.title = 'Rust & PostgreSQL Summit — FCAJ Da Nang';

    const { rerender } = render(
      <TitleHarness title={null} preserveInitial fallbackTitle="Event" />,
    );
    expect(document.title).toBe('Rust & PostgreSQL Summit — FCAJ Da Nang');

    rerender(
      <TitleHarness
        title="Rust & PostgreSQL Summit"
        preserveInitial
        fallbackTitle="Event"
      />,
    );
    expect(document.title).toBe('Rust & PostgreSQL Summit — FCAJ Da Nang');
  });

  it('overwrites stale prior-route title immediately on SPA transition even while loading', () => {
    const view = render(<TitleHarness title="Browse events" />);
    expect(document.title).toBe('Browse events — FCAJ Da Nang');

    view.rerender(
      <TitleHarness title={null} preserveInitial fallbackTitle="Event" />,
    );
    expect(document.title).toBe('Event — FCAJ Da Nang');

    view.rerender(
      <TitleHarness
        title="[Canceled] Docker Workshop"
        preserveInitial
        fallbackTitle="Event"
      />,
    );
    expect(document.title).toBe('[Canceled] Docker Workshop — FCAJ Da Nang');
  });

  it('keeps single <title> and required default SEO/OpenGraph/Twitter tags in frontend/index.html without inline script/style', () => {
    const html = indexHtml;

    expect(html).toContain('<!-- fcaj-seo:start -->');
    expect(html).toContain('<!-- fcaj-seo:end -->');
    expect(html).toContain('<title>FCAJ Da Nang</title>');
    expect(html).toContain('<meta');
    expect(html).toContain('name="description"');
    expect(html).toContain('property="og:title"');
    expect(html).toContain('property="og:description"');
    expect(html).toContain('name="twitter:card"');
    expect(html.match(/<title>/g)?.length).toBe(1);

    // CSP compliance: zero inline <script> and zero inline style=. The classic same-origin
    // /theme-init.js (served by the backend) runs first, before the Vite module entry.
    expect(html).not.toMatch(/\son[a-z]+\s*=/i);
    expect(html).not.toMatch(/\sstyle\s*=/i);
    const scriptTags = html.match(/<script\b[^>]*>/gi) ?? [];
    expect(scriptTags.length).toBe(2);
    expect(scriptTags[0]).toContain('src="/theme-init.js"');
    expect(scriptTags[0]).not.toMatch(/\stype\s*=/i);
    expect(scriptTags[1]).toContain('src="/src/main.tsx"');
    expect(scriptTags[1]).toContain('type="module"');
    expect(html).not.toMatch(/<script\b[^>]*>\s*[^<\s]/i);
  });
});