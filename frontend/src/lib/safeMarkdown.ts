export type SafeInlineNode =
  | { type: 'text'; value: string }
  | { type: 'strong'; children: SafeInlineNode[] }
  | { type: 'emphasis'; children: SafeInlineNode[] }
  | { type: 'strikethrough'; children: SafeInlineNode[] }
  | { type: 'inline_code'; value: string }
  | { type: 'link'; href: string; children: SafeInlineNode[] }
  | { type: 'line_break' };

export type SafeBlockNode =
  | { type: 'heading'; level: 3 | 4 | 5; children: SafeInlineNode[] }
  | { type: 'paragraph'; children: SafeInlineNode[] }
  | { type: 'unordered_list'; items: SafeInlineNode[][] }
  | { type: 'ordered_list'; items: SafeInlineNode[][] }
  | { type: 'blockquote'; children: SafeBlockNode[] }
  | { type: 'code_block'; language?: string; code: string }
  | { type: 'thematic_break' };

const MAX_INLINE_DEPTH = 3;
const MAX_BLOCKQUOTE_DEPTH = 3;

/**
 * Strictly validates a Markdown link destination.
 * Strips ASCII/C1 control and whitespace characters before URL parsing and allows
 * ONLY `https:` and `mailto:` protocols. All other schemes (`javascript:`, `data:`,
 * `vbscript:`, `http:`, `blob:`, `file:`, relative paths) return `null`.
 */
function stripHrefControlAndSpaceChars(rawHref: string): string {
  let out = '';
  for (let i = 0; i < rawHref.length; i += 1) {
    const code = rawHref.charCodeAt(i);
    if (code <= 0x20 || (code >= 0x7f && code <= 0x9f)) {
      continue;
    }
    out += rawHref[i];
  }
  return out;
}

export function sanitizeMarkdownHref(rawHref: string): string | null {
  const cleaned = stripHrefControlAndSpaceChars(rawHref);
  if (!cleaned || cleaned.startsWith('//')) {
    return null;
  }
  try {
    const parsed = new URL(cleaned);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'mailto:') {
      return null;
    }
    if (parsed.protocol === 'https:' && !parsed.hostname) {
      return null;
    }
    if (parsed.protocol === 'mailto:' && !parsed.pathname.includes('@')) {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

function appendText(nodes: SafeInlineNode[], text: string): void {
  if (!text) return;
  const last = nodes[nodes.length - 1];
  if (last && last.type === 'text') {
    last.value += text;
  } else {
    nodes.push({ type: 'text', value: text });
  }
}

function findLinkEnd(input: string, openBracketIdx: number): {
  label: string;
  rawUrl: string;
  endIdx: number;
} | null {
  // Scan forward for unescaped `]` without crossing nested `[` unnecessarily
  let closeBracket = -1;
  let bracketBalance = 1;
  for (let i = openBracketIdx + 1; i < input.length; i += 1) {
    const ch = input[i];
    if (ch === '[') {
      bracketBalance += 1;
    } else if (ch === ']') {
      bracketBalance -= 1;
      if (bracketBalance === 0) {
        closeBracket = i;
        break;
      }
    }
  }
  if (closeBracket === -1 || input[closeBracket + 1] !== '(') {
    return null;
  }

  let parenBalance = 1;
  let closeParen = -1;
  for (let j = closeBracket + 2; j < input.length; j += 1) {
    const ch = input[j];
    if (ch === '(') {
      parenBalance += 1;
    } else if (ch === ')') {
      parenBalance -= 1;
      if (parenBalance === 0) {
        closeParen = j;
        break;
      }
    }
  }
  if (closeParen === -1) {
    return null;
  }

  const label = input.slice(openBracketIdx + 1, closeBracket);
  let rawUrl = input.slice(closeBracket + 2, closeParen).trim();
  // Strip optional Markdown title: `https://example.com "Title"`
  const spaceIdx = rawUrl.search(/\s/);
  if (spaceIdx !== -1) {
    rawUrl = rawUrl.slice(0, spaceIdx);
  }
  if (rawUrl.startsWith('<') && rawUrl.endsWith('>')) {
    rawUrl = rawUrl.slice(1, -1);
  }

  return {
    label,
    rawUrl,
    endIdx: closeParen + 1,
  };
}

export function parseInlineMarkdown(
  input: string,
  depth = 0,
  allowLinks = true,
): SafeInlineNode[] {
  if (!input) return [];
  if (depth > MAX_INLINE_DEPTH) {
    return [{ type: 'text', value: input }];
  }

  const nodes: SafeInlineNode[] = [];
  const len = input.length;
  let i = 0;

  // Negative memoization cursors guarantee strictly O(N) runtime on pathological inputs like `****...`
  let noBacktickAfter = -1;
  let noDoubleStarAfter = -1;
  let noSingleStarAfter = -1;
  let noDoubleTildeAfter = -1;
  let noLinkAfter = -1;

  while (i < len) {
    const ch = input[i];

    // 1. Inline code: `code`
    if (ch === '`' && (noBacktickAfter === -1 || i < noBacktickAfter)) {
      const closeIdx = input.indexOf('`', i + 1);
      if (closeIdx === -1) {
        noBacktickAfter = i;
      } else if (closeIdx > i + 1) {
        nodes.push({ type: 'inline_code', value: input.slice(i + 1, closeIdx) });
        i = closeIdx + 1;
        continue;
      }
    }

    // 2. Image syntax: ![alt](url) -> never emits <img>; safe https link or plain text
    if (allowLinks && ch === '!' && input[i + 1] === '[' && (noLinkAfter === -1 || i < noLinkAfter)) {
      const parsed = findLinkEnd(input, i + 1);
      if (!parsed) {
        if (input.indexOf('](', i + 2) === -1) {
          noLinkAfter = i;
        }
      } else {
        const safeHref = sanitizeMarkdownHref(parsed.rawUrl);
        const cleanAlt = parsed.label.trim();
        const displayLabel = cleanAlt ? `View image: ${cleanAlt}` : 'View image';
        if (safeHref && safeHref.startsWith('https://')) {
          nodes.push({
            type: 'link',
            href: safeHref,
            children: [{ type: 'text', value: displayLabel }],
          });
        } else {
          appendText(nodes, cleanAlt || displayLabel);
        }
        i = parsed.endIdx;
        continue;
      }
    }

    // 3. Explicit link: [label](url)
    if (allowLinks && ch === '[' && (noLinkAfter === -1 || i < noLinkAfter)) {
      const parsed = findLinkEnd(input, i);
      if (!parsed) {
        if (input.indexOf('](', i + 1) === -1) {
          noLinkAfter = i;
        }
      } else {
        const safeHref = sanitizeMarkdownHref(parsed.rawUrl);
        const labelChildren = parseInlineMarkdown(parsed.label || parsed.rawUrl, depth + 1, false);
        if (safeHref) {
          nodes.push({
            type: 'link',
            href: safeHref,
            children: labelChildren.length > 0 ? labelChildren : [{ type: 'text', value: safeHref }],
          });
        } else {
          // Degrade unsafe schemes (`javascript:`, `data:`, `http:`, etc.) to plain text
          for (const child of labelChildren) {
            if (child.type === 'text') {
              appendText(nodes, child.value);
            } else {
              nodes.push(child);
            }
          }
        }
        i = parsed.endIdx;
        continue;
      }
    }

    // 4. Bare https:// autolink
    if (
      allowLinks &&
      ch === 'h' &&
      input.startsWith('https://', i) &&
      (i === 0 || /[\s([>]/.test(input[i - 1]))
    ) {
      let end = i + 8;
      while (end < len && !/[\s<>"']/.test(input[end])) {
        end += 1;
      }
      // Trim trailing sentence punctuation while keeping balanced parens
      while (end > i + 8 && /[.,;:!?]/.test(input[end - 1])) {
        end -= 1;
      }
      if (end > i + 8 && input[end - 1] === ')') {
        const candidateSlice = input.slice(i, end);
        const opens = (candidateSlice.match(/\(/g) || []).length;
        const closes = (candidateSlice.match(/\)/g) || []).length;
        if (closes > opens) {
          end -= 1;
        }
      }
      const rawAuto = input.slice(i, end);
      const safeHref = sanitizeMarkdownHref(rawAuto);
      if (safeHref) {
        nodes.push({
          type: 'link',
          href: safeHref,
          children: [{ type: 'text', value: rawAuto }],
        });
        i = end;
        continue;
      }
    }

    // 5. Bold: **...**
    if (
      ch === '*' &&
      input[i + 1] === '*' &&
      (noDoubleStarAfter === -1 || i < noDoubleStarAfter)
    ) {
      const closeIdx = input.indexOf('**', i + 2);
      if (closeIdx === -1) {
        noDoubleStarAfter = i;
      } else if (closeIdx > i + 2) {
        nodes.push({
          type: 'strong',
          children: parseInlineMarkdown(input.slice(i + 2, closeIdx), depth + 1, allowLinks),
        });
        i = closeIdx + 2;
        continue;
      }
    }

    // 6. Strikethrough: ~~...~~
    if (
      ch === '~' &&
      input[i + 1] === '~' &&
      (noDoubleTildeAfter === -1 || i < noDoubleTildeAfter)
    ) {
      const closeIdx = input.indexOf('~~', i + 2);
      if (closeIdx === -1) {
        noDoubleTildeAfter = i;
      } else if (closeIdx > i + 2) {
        nodes.push({
          type: 'strikethrough',
          children: parseInlineMarkdown(input.slice(i + 2, closeIdx), depth + 1, allowLinks),
        });
        i = closeIdx + 2;
        continue;
      }
    }

    // 7. Emphasis: *...*
    if (
      ch === '*' &&
      input[i + 1] !== '*' &&
      input[i + 1] !== ' ' &&
      (noSingleStarAfter === -1 || i < noSingleStarAfter)
    ) {
      let searchFrom = i + 1;
      let closeIdx = -1;
      while (searchFrom < len) {
        const candidate = input.indexOf('*', searchFrom);
        if (candidate === -1) {
          noSingleStarAfter = i;
          break;
        }
        if (input[candidate + 1] === '*') {
          searchFrom = candidate + 2;
          continue;
        }
        if (candidate > i + 1 && input[candidate - 1] !== ' ') {
          closeIdx = candidate;
        }
        break;
      }
      if (closeIdx !== -1) {
        nodes.push({
          type: 'emphasis',
          children: parseInlineMarkdown(input.slice(i + 1, closeIdx), depth + 1, allowLinks),
        });
        i = closeIdx + 1;
        continue;
      }
    }

    appendText(nodes, ch);
    i += 1;
  }

  return nodes;
}

function isThematicBreak(trimmed: string): boolean {
  if (trimmed.length < 3) return false;
  return /^(-{3,}|\*{3,}|_{3,})$/.test(trimmed.replace(/\s+/g, ''));
}

function matchHeading(line: string): { level: 3 | 4 | 5; text: string } | null {
  const m = /^\s{0,3}(#{1,6})\s+(.+?)\s*#*$/.exec(line);
  if (!m) return null;
  const hashes = m[1].length;
  const level: 3 | 4 | 5 = hashes <= 3 ? 3 : hashes === 4 ? 4 : 5;
  return { level, text: m[2] };
}

function matchUnorderedItem(line: string): string | null {
  const m = /^\s{0,3}[-*+]\s+(.+)$/.exec(line);
  return m ? m[1] : null;
}

function matchOrderedItem(line: string): string | null {
  const m = /^\s{0,3}\d+\.\s+(.+)$/.exec(line);
  return m ? m[1] : null;
}

function matchBlockquote(line: string): string | null {
  const m = /^\s{0,3}>\s?(.*)$/.exec(line);
  return m ? m[1] : null;
}

function matchCodeFence(line: string): string | null {
  const m = /^\s{0,3}```([a-zA-Z0-9_+-]*)\s*$/.exec(line);
  return m ? m[1] : null;
}

export function parseSafeMarkdown(raw: string, quoteDepth = 0): SafeBlockNode[] {
  if (!raw) return [];
  const normalized = raw.replace(/\r\n?/g, '\n');
  const lines = normalized.split('\n');
  const blocks: SafeBlockNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // 1. Fenced code block
    const fenceLang = matchCodeFence(line);
    if (fenceLang !== null) {
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && matchCodeFence(lines[i]) === null) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) {
        i += 1; // consume closing ```
      }
      blocks.push({
        type: 'code_block',
        language: fenceLang || undefined,
        code: codeLines.join('\n'),
      });
      continue;
    }

    // 2. Thematic break
    if (isThematicBreak(trimmed)) {
      blocks.push({ type: 'thematic_break' });
      i += 1;
      continue;
    }

    // 3. Heading (#..###### clamped to h3..h5)
    const heading = matchHeading(line);
    if (heading) {
      blocks.push({
        type: 'heading',
        level: heading.level,
        children: parseInlineMarkdown(heading.text),
      });
      i += 1;
      continue;
    }

    // 4. Blockquote
    const quoteFirst = matchBlockquote(line);
    if (quoteFirst !== null) {
      const quoteLines: string[] = [quoteFirst];
      i += 1;
      while (i < lines.length) {
        const nextQ = matchBlockquote(lines[i]);
        if (nextQ === null) break;
        quoteLines.push(nextQ);
        i += 1;
      }
      const innerText = quoteLines.join('\n');
      const innerBlocks: SafeBlockNode[] =
        quoteDepth < MAX_BLOCKQUOTE_DEPTH
          ? parseSafeMarkdown(innerText, quoteDepth + 1)
          : [{ type: 'paragraph', children: parseInlineMarkdown(innerText) }];
      blocks.push({
        type: 'blockquote',
        children:
          innerBlocks.length > 0
            ? innerBlocks
            : [{ type: 'paragraph', children: [{ type: 'text', value: '' }] }],
      });
      continue;
    }

    // 5. Unordered list
    const ulFirst = matchUnorderedItem(line);
    if (ulFirst !== null) {
      const items: SafeInlineNode[][] = [parseInlineMarkdown(ulFirst)];
      i += 1;
      while (i < lines.length) {
        const nextItem = matchUnorderedItem(lines[i]);
        if (nextItem === null) break;
        items.push(parseInlineMarkdown(nextItem));
        i += 1;
      }
      blocks.push({ type: 'unordered_list', items });
      continue;
    }

    // 6. Ordered list
    const olFirst = matchOrderedItem(line);
    if (olFirst !== null) {
      const items: SafeInlineNode[][] = [parseInlineMarkdown(olFirst)];
      i += 1;
      while (i < lines.length) {
        const nextItem = matchOrderedItem(lines[i]);
        if (nextItem === null) break;
        items.push(parseInlineMarkdown(nextItem));
        i += 1;
      }
      blocks.push({ type: 'ordered_list', items });
      continue;
    }

    // 7. Paragraph (preserving single `\n` soft line breaks for plain-text backwards compatibility)
    const paraLines: string[] = [line];
    i += 1;
    while (i < lines.length) {
      const nextLine = lines[i];
      const nextTrimmed = nextLine.trim();
      if (
        !nextTrimmed ||
        matchCodeFence(nextLine) !== null ||
        isThematicBreak(nextTrimmed) ||
        matchHeading(nextLine) !== null ||
        matchBlockquote(nextLine) !== null ||
        matchUnorderedItem(nextLine) !== null ||
        matchOrderedItem(nextLine) !== null
      ) {
        break;
      }
      paraLines.push(nextLine);
      i += 1;
    }

    const paraChildren: SafeInlineNode[] = [];
    paraLines.forEach((pLine, idx) => {
      if (idx > 0) {
        paraChildren.push({ type: 'line_break' });
      }
      paraChildren.push(...parseInlineMarkdown(pLine));
    });
    blocks.push({ type: 'paragraph', children: paraChildren });
  }

  return blocks;
}
