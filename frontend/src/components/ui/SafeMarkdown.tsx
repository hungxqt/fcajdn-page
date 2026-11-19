import { Fragment, useMemo, type ReactNode } from 'react';
import {
  parseSafeMarkdown,
  type SafeBlockNode,
  type SafeInlineNode,
} from '../../lib/safeMarkdown';

function renderInlines(nodes: SafeInlineNode[], keyPrefix: string): ReactNode[] {
  return nodes.map((node, index) => {
    const key = `${keyPrefix}-${index}`;
    switch (node.type) {
      case 'text':
        return <Fragment key={key}>{node.value}</Fragment>;
      case 'line_break':
        return <br key={key} />;
      case 'inline_code':
        return <code key={key}>{node.value}</code>;
      case 'strong':
        return <strong key={key}>{renderInlines(node.children, key)}</strong>;
      case 'emphasis':
        return <em key={key}>{renderInlines(node.children, key)}</em>;
      case 'strikethrough':
        return <del key={key}>{renderInlines(node.children, key)}</del>;
      case 'link':
        return (
          <a key={key} href={node.href} target="_blank" rel="noopener noreferrer">
            {renderInlines(node.children, key)}
          </a>
        );
    }
  });
}

function renderBlocks(blocks: SafeBlockNode[], keyPrefix: string): ReactNode[] {
  return blocks.map((block, index) => {
    const key = `${keyPrefix}-b${index}`;
    switch (block.type) {
      case 'heading': {
        if (block.level === 3) {
          return <h3 key={key}>{renderInlines(block.children, key)}</h3>;
        }
        if (block.level === 4) {
          return <h4 key={key}>{renderInlines(block.children, key)}</h4>;
        }
        return <h5 key={key}>{renderInlines(block.children, key)}</h5>;
      }
      case 'paragraph':
        return <p key={key}>{renderInlines(block.children, key)}</p>;
      case 'unordered_list':
        return (
          <ul key={key}>
            {block.items.map((item, itemIdx) => (
              <li key={`${key}-li${itemIdx}`}>{renderInlines(item, `${key}-li${itemIdx}`)}</li>
            ))}
          </ul>
        );
      case 'ordered_list':
        return (
          <ol key={key}>
            {block.items.map((item, itemIdx) => (
              <li key={`${key}-oli${itemIdx}`}>{renderInlines(item, `${key}-oli${itemIdx}`)}</li>
            ))}
          </ol>
        );
      case 'blockquote':
        return <blockquote key={key}>{renderBlocks(block.children, key)}</blockquote>;
      case 'code_block':
        return (
          <pre key={key} data-language={block.language || undefined}>
            <code>{block.code}</code>
          </pre>
        );
      case 'thematic_break':
        return <hr key={key} />;
    }
  });
}

export function SafeMarkdown({
  content,
  className = '',
}: {
  content: string | null | undefined;
  className?: string;
}) {
  const blocks = useMemo(() => parseSafeMarkdown(content ?? ''), [content]);
  if (blocks.length === 0) {
    return null;
  }
  const combinedClassName = ['safe-markdown', className].filter(Boolean).join(' ');
  return <div className={combinedClassName}>{renderBlocks(blocks, 'md')}</div>;
}
