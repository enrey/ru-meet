const LIST_ITEM = /^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?(.*)$/;

export function summaryLinkKey(text: string): string {
  return text.replace(/<br\s*\/?>/gi, ' ').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '');
}

export function summaryListItems(markdown: string): string[] {
  const items: string[] = [];
  let open = false;
  for (const line of markdown.replace(/\r\n/g, '\n').split('\n')) {
    const item = LIST_ITEM.exec(line);
    if (item) {
      items.push(item[1].trim());
      open = true;
    } else if (open && line.trim() && !/^\s*(?:#|\||>|```|~~~)/.test(line)) {
      items[items.length - 1] += ` ${line.trim()}`;
    } else {
      open = false;
    }
  }
  return items.filter(Boolean);
}

export interface MarkdownNode {
  type: string;
  tagName?: string;
  value?: string;
  children?: MarkdownNode[];
}

export function ownItemText(node: MarkdownNode): string {
  if (node.type === 'text') return node.value ?? '';
  if (node.tagName === 'ul' || node.tagName === 'ol') return '';
  return (node.children ?? []).map(ownItemText).join('');
}
