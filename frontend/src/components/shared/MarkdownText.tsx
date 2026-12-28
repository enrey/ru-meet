import { Children, cloneElement, Fragment, isValidElement, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { ownItemText, type MarkdownNode } from '@/lib/summary-links';

function withItemEnd(children: ReactNode, end: ReactNode): ReactNode {
  const parts = Children.toArray(children);
  const nested = parts.findIndex((part) => isValidElement(part) && (part.type === 'ul' || part.type === 'ol'));
  const own = nested < 0 ? parts : parts.slice(0, nested);
  const last = own.findLastIndex((part) => typeof part !== 'string' || part.trim() !== '');
  const tail = own[last];
  const inside = isValidElement<{ children?: ReactNode }>(tail) && tail.type === 'p'
    ? cloneElement(tail, undefined, tail.props.children, end)
    : <Fragment key="item-end">{tail}{end}</Fragment>;
  return [...own.slice(0, Math.max(last, 0)), inside, ...(nested < 0 ? [] : parts.slice(nested))];
}

export function MarkdownText({ children, itemEnd }: { children: string; itemEnd?: (text: string) => ReactNode }) {
  return (
    <ReactMarkdown
      remarkPlugins={[remarkGfm]}
      components={{
        a: ({ href, children: label }) => (
          <a
            href={href}
            className="text-indigo-600 underline"
            onClick={(event) => {
              event.preventDefault();
              if (href && /^https:\/\//.test(href)) void invoke('open_external_url', { url: href });
            }}
          >
            {label}
          </a>
        ),
        ...(itemEnd && {
          li: ({ node, children: content, ...props }) => {
            const end = node && itemEnd(ownItemText(node as MarkdownNode));
            return <li {...props}>{end ? withItemEnd(content, end) : content}</li>;
          },
        }),
      }}
    >
      {children}
    </ReactMarkdown>
  );
}
