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

  it('formats Vietnamese page titles, strips control chars, and truncates >120 chars cleanly', () => {
    expect(formatDocumentTitle('Khám phá sự kiện')).toBe('Khám phá sự kiện — FCAJ Sharing');
    expect(formatDocumentTitle(null)).toBe(DEFAULT_DOCUMENT_TITLE);
    expect(formatDocumentTitle('   \n\t  ')).toBe(DEFAULT_DOCUMENT_TITLE);
    expect(formatDocumentTitle('Sự\u0000 kiện\r\n\tđặc biệt\u001b')).toBe(
      'Sự kiện đặc biệt — FCAJ Sharing',
    );

    const longVietnamese = 'Sự kiện chia sẻ kỹ thuật chuyên sâu tiếng Việt '.repeat(5).trim();
    const formatted = formatDocumentTitle(longVietnamese);
    const segment = formatted.replace(/ — FCAJ Sharing$/, '');
    expect(Array.from(segment).length).toBeLessThanOrEqual(MAX_DOCUMENT_TITLE_SEGMENT_CHARS);
    expect(segment.endsWith('…')).toBe(true);
    expect(formatted.endsWith(' — FCAJ Sharing')).toBe(true);
  });

  it('preserves initial server-injected <title> while loading on cold load, then updates cleanly', () => {
    document.title = 'Rust & PostgreSQL Summit — FCAJ Sharing';

    const { rerender } = render(
      <TitleHarness title={null} preserveInitial fallbackTitle="Chi tiết sự kiện" />,
    );
    expect(document.title).toBe('Rust & PostgreSQL Summit — FCAJ Sharing');

    rerender(
      <TitleHarness
        title="Rust & PostgreSQL Summit"
        preserveInitial
        fallbackTitle="Chi tiết sự kiện"
      />,
    );
    expect(document.title).toBe('Rust & PostgreSQL Summit — FCAJ Sharing');
  });

  it('overwrites stale prior-route title immediately on SPA transition even while loading', () => {
    const view = render(<TitleHarness title="Khám phá sự kiện" />);
    expect(document.title).toBe('Khám phá sự kiện — FCAJ Sharing');

    view.rerender(
      <TitleHarness title={null} preserveInitial fallbackTitle="Chi tiết sự kiện" />,
    );
    expect(document.title).toBe('Chi tiết sự kiện — FCAJ Sharing');

    view.rerender(
      <TitleHarness
        title="[Đã hủy] Workshop Docker"
        preserveInitial
        fallbackTitle="Chi tiết sự kiện"
      />,
    );
    expect(document.title).toBe('[Đã hủy] Workshop Docker — FCAJ Sharing');
  });

  it('keeps single <title> and required default SEO/OpenGraph/Twitter tags in frontend/index.html without inline script/style', () => {
    const html = indexHtml;

    expect(html).toContain('<!-- fcaj-seo:start -->');
    expect(html).toContain('<!-- fcaj-seo:end -->');
    expect(html).toContain('<title>FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật</title>');
    expect(html).toContain('<meta name="description"');
    expect(html).toContain('property="og:title"');
    expect(html).toContain('property="og:description"');
    expect(html).toContain('name="twitter:card"');
    expect(html.match(/<title>/g)?.length).toBe(1);

    // CSP compliance: zero inline <script> (only module src="/src/main.tsx") and zero inline style=
    expect(html).not.toMatch(/\son[a-z]+\s*=/i);
    expect(html).not.toMatch(/\sstyle\s*=/i);
    const scriptTags = html.match(/<script\b[^>]*>/gi) ?? [];
    expect(scriptTags.length).toBe(1);
    expect(scriptTags[0]).toContain('src="/src/main.tsx"');
  });
});
