import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';

function StatefulMarkdownEditor() {
  const [value, setValue] = useState('# Tiêu đề\n**Đậm** và <script>alert(1)</script>');
  return (
    <MarkdownEditorField
      id="md-desc"
      label="Description"
      value={value}
      maxLength={20000}
      onChange={setValue}
    />
  );
}

describe('SafeMarkdown component (XSS & CSP invariants)', () => {
  it('renders formatted Markdown with safe external links and soft line breaks', () => {
    const { container } = render(
      <SafeMarkdown
        content={[
          '# Chương trình hội thảo',
          '#### Phiên sáng',
          'Dòng giới thiệu 1',
          'Dòng giới thiệu 2 với **Rust 1.95**, *Tokio*, ~~cũ~~ và [Tài liệu](https://loco.rs/docs).',
          'Liên hệ: [BTC](mailto:team@example.com) hoặc https://example.org/agenda.',
          '',
          '- Mục 1',
          '- Mục 2',
          '',
          '1. Bước một',
          '2. Bước hai',
          '',
          '> Lưu ý dành cho người tham dự.',
          '',
          '```bash',
          '<script>should_stay_plain_code</script>',
          '```',
          '',
          '---',
        ].join('\n')}
      />,
    );

    expect(container.querySelector('h1')).toBeNull();
    expect(container.querySelector('h2')).toBeNull();
    expect(screen.getByRole('heading', { level: 3, name: 'Chương trình hội thảo' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 4, name: 'Phiên sáng' })).toBeInTheDocument();
    expect(container.querySelector('br')).not.toBeNull();
    expect(container.querySelector('strong')?.textContent).toBe('Rust 1.95');
    expect(container.querySelector('em')?.textContent).toBe('Tokio');
    expect(container.querySelector('del')?.textContent).toBe('cũ');
    expect(container.querySelector('ul')?.querySelectorAll('li').length).toBe(2);
    expect(container.querySelector('ol')?.querySelectorAll('li').length).toBe(2);
    expect(container.querySelector('blockquote')).not.toBeNull();
    expect(container.querySelector('pre code')?.textContent).toBe(
      '<script>should_stay_plain_code</script>',
    );
    expect(container.querySelector('hr')).not.toBeNull();

    const docsLink = screen.getByRole('link', { name: 'Tài liệu' });
    expect(docsLink).toHaveAttribute('href', 'https://loco.rs/docs');
    expect(docsLink).toHaveAttribute('target', '_blank');
    expect(docsLink).toHaveAttribute('rel', 'noopener noreferrer');

    const mailLink = screen.getByRole('link', { name: 'BTC' });
    expect(mailLink).toHaveAttribute('href', 'mailto:team@example.com');

    const autoLink = screen.getByRole('link', { name: 'https://example.org/agenda' });
    expect(autoLink).toHaveAttribute('href', 'https://example.org/agenda');

    expect(container.querySelector('[style]')).toBeNull();
  });

  it('escapes raw HTML/SVG/iframe injections and neutralizes unsafe link/image schemes', () => {
    const adversarial = [
      '<script>window.__xss = true;</script>',
      '<img src=x onerror="alert(1)">',
      '<svg onload="alert(1)"><circle /></svg>',
      '<iframe src="https://evil.example/frame"></iframe>',
      '<a href="javascript:alert(1)">Raw HTML Link</a>',
      '[Bấm vào đây](javascript:alert(1))',
      '[Obfuscated](JaVaScRiPt\t:alert(2))',
      '[VBScript](vbscript:msgbox(1))',
      '[Data URI](data:text/html,<script>alert(3)</script>)',
      '[HTTP thường](http://insecure.example/test)',
      '[Relative](/admin/events)',
      '![Tracking Pixel](https://evil.example/pixel.png)',
      '![Bad Image](javascript:alert(4))',
    ].join('\n\n');

    const { container } = render(<SafeMarkdown content={adversarial} />);

    expect(container.querySelector('script')).toBeNull();
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('svg')).toBeNull();
    expect(container.querySelector('iframe')).toBeNull();
    expect(container.querySelector('[style]')).toBeNull();

    // Raw HTML is rendered as escaped literal text
    expect(screen.getByText('<script>window.__xss = true;</script>')).toBeInTheDocument();
    expect(screen.getByText('<img src=x onerror="alert(1)">')).toBeInTheDocument();
    expect(screen.getByText('<svg onload="alert(1)"><circle /></svg>')).toBeInTheDocument();
    expect(
      screen.getByText('<iframe src="https://evil.example/frame"></iframe>'),
    ).toBeInTheDocument();

    // Disallowed schemes render as plain text, NOT links
    expect(screen.queryByRole('link', { name: 'Bấm vào đây' })).toBeNull();
    expect(screen.getByText('Bấm vào đây')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Obfuscated' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'VBScript' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Data URI' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'HTTP thường' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Relative' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Bad Image' })).toBeNull();

    // Safe Markdown image syntax becomes an explicit text link without auto-fetching <img>
    const imageFallbackLink = screen.getByRole('link', { name: 'View image: Tracking Pixel' });
    expect(imageFallbackLink).toHaveAttribute('href', 'https://evil.example/pixel.png');
    expect(container.querySelector('img')).toBeNull();
  });

  it('renders nothing for empty/whitespace-only markdown', () => {
    const { container } = render(<SafeMarkdown content={'   \n\n  '} />);
    expect(container.firstChild).toBeNull();
  });

  it('supports accessible Write / Preview tabs with keyboard navigation and SafeMarkdown preview', () => {
    const { container } = render(<StatefulMarkdownEditor />);

    const writeTab = screen.getByRole('tab', { name: 'Write' });
    const previewTab = screen.getByRole('tab', { name: 'Preview' });

    expect(writeTab).toHaveAttribute('aria-selected', 'true');
    expect(previewTab).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByLabelText('Description')).toBeVisible();

    // Switch via ArrowRight key (selection follows focus)
    fireEvent.keyDown(writeTab, { key: 'ArrowRight' });
    expect(previewTab).toHaveAttribute('aria-selected', 'true');
    expect(writeTab).toHaveAttribute('aria-selected', 'false');
    const previewPanel = screen.getByRole('tabpanel', { name: 'Preview' });
    expect(within(previewPanel).getByRole('heading', { level: 3, name: 'Tiêu đề' })).toBeVisible();
    expect(container.querySelector('script')).toBeNull();
    expect(within(previewPanel).getByText(/<script>alert\(1\)<\/script>/)).toBeInTheDocument();

    // Switch back via clicking Write
    fireEvent.click(writeTab);
    expect(writeTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByLabelText('Description')).toBeVisible();
  });
});
