import { describe, expect, it } from 'vitest';
import { parseInlineMarkdown, parseSafeMarkdown, sanitizeMarkdownHref } from '../safeMarkdown';

describe('safeMarkdown AST parser and strict URL sanitizer', () => {
  it('allows only https: and mailto: URLs and strips control or whitespace obfuscation', () => {
    expect(sanitizeMarkdownHref('https://loco.rs/docs')).toBe('https://loco.rs/docs');
    expect(sanitizeMarkdownHref('https://example.com/a(b)/c')).toBe('https://example.com/a(b)/c');
    expect(sanitizeMarkdownHref('mailto:organizer@example.com')).toBe('mailto:organizer@example.com');
    expect(sanitizeMarkdownHref('javascript:alert(1)')).toBeNull();
    expect(sanitizeMarkdownHref('JaVaScRiPt\n\t:alert(1)')).toBeNull();
    expect(sanitizeMarkdownHref('\u0000java\u0009script\u007f:alert(1)')).toBeNull();
    expect(sanitizeMarkdownHref('data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==')).toBeNull();
    expect(sanitizeMarkdownHref('vbscript:msgbox(1)')).toBeNull();
    expect(sanitizeMarkdownHref('file:///etc/passwd')).toBeNull();
    expect(sanitizeMarkdownHref('ftp://files.example.com/archive.zip')).toBeNull();
    expect(sanitizeMarkdownHref('http://insecure.example.com/path')).toBeNull();
    expect(sanitizeMarkdownHref('//evil.example.com/path')).toBeNull();
    expect(sanitizeMarkdownHref('/relative/path')).toBeNull();
    expect(sanitizeMarkdownHref('#fragment-only')).toBeNull();
    expect(sanitizeMarkdownHref('mailto:missing-at-sign')).toBeNull();
    expect(sanitizeMarkdownHref('')).toBeNull();
  });

  it('parses headings clamped to h3..h5, lists, code blocks, quotes, and soft breaks', () => {
    const ast = parseSafeMarkdown([
      '# Main heading', '#### Level 4 section', '###### Level 6 section', '',
      'First line', 'Second line with **bold**, *italic*, ~~struck~~, and `cargo test`.', '',
      '- Item A', '- Item B', '', '1. Step 1', '2. Step 2', '', '> Important note', '',
      '```rust', 'fn main() {}', '```', '', '---',
    ].join('\n'));
    expect(ast[0]).toMatchObject({ type: 'heading', level: 3 });
    expect(ast[1]).toMatchObject({ type: 'heading', level: 4 });
    expect(ast[2]).toMatchObject({ type: 'heading', level: 5 });
    expect(ast[3]?.type).toBe('paragraph');
    expect(ast[4]?.type).toBe('unordered_list');
    expect(ast[5]?.type).toBe('ordered_list');
    expect(ast[6]?.type).toBe('blockquote');
    expect(ast[7]).toMatchObject({ type: 'code_block', language: 'rust', code: 'fn main() {}' });
    expect(ast[8]).toMatchObject({ type: 'thematic_break' });
  });

  it('handles autolink punctuation, image degradation, and nested inline limits', () => {
    const nodes = parseInlineMarkdown(
      'See (https://loco.rs/docs). and ![Unsafe alt](javascript:alert(1)) with [Docs](<https://example.org/guide> "Guide").',
    );
    const links = nodes.filter((n) => n.type === 'link');
    expect(links).toHaveLength(2);
    expect(links[0]?.href).toBe('https://loco.rs/docs');
    expect(links[1]?.href).toBe('https://example.org/guide');
    const textJoined = nodes.filter((n) => n.type === 'text').map((n) => n.value).join('');
    expect(textJoined).toContain('Unsafe alt');
    const deep = '**'.repeat(20) + 'text' + '**'.repeat(20);
    expect(() => parseInlineMarkdown(deep)).not.toThrow();
    expect(parseSafeMarkdown('')).toEqual([]);
    expect(parseSafeMarkdown('   \n\n\t  ')).toEqual([]);
  });

  it('parses 20,000-character pathological inputs in linear time', () => {
    const pathological = `${'*'.repeat(7000)}${'['.repeat(4000)}text${'~'.repeat(5000)}${'`'.repeat(4000)}`;
    expect(pathological.length).toBeGreaterThanOrEqual(20000);
    const start = performance.now();
    const blocks = parseSafeMarkdown(pathological);
    const elapsed = performance.now() - start;
    expect(blocks.length).toBe(1);
    expect(elapsed).toBeLessThan(100);
  });
});
