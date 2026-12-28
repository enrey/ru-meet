import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { SummaryLinkDto } from '@/bindings/SummaryLinkDto';
import { summaryLinkKey } from '@/lib/summary-links';

export type FindSummaryLink = (text: string) => SummaryLinkDto | undefined;

export function useSummaryLinks(meetingId: string, items: string[]): FindSummaryLink {
  const [links, setLinks] = useState<ReadonlyMap<string, SummaryLinkDto>>(new Map());

  useEffect(() => {
    let active = true;
    setLinks(new Map());
    if (items.length === 0) return;
    invoke<(SummaryLinkDto | null)[]>('summary_links', { meetingId, items })
      .then((found) => {
        if (!active) return;
        setLinks(new Map(items.flatMap((item, index) => {
          const link = found[index];
          return link ? [[summaryLinkKey(item), link] as const] : [];
        })));
      })
      .catch((error) => console.error('Could not link the summary to the recording:', error));
    return () => { active = false; };
  }, [meetingId, items]);

  return useCallback((text) => links.get(summaryLinkKey(text)), [links]);
}
