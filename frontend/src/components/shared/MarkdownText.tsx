import { invoke } from '@tauri-apps/api/core';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';

export function MarkdownText({ children }: { children: string }) {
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
      }}
    >
      {children}
    </ReactMarkdown>
  );
}
