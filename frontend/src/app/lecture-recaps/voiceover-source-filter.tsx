'use client';

import { useMemo } from 'react';
import { useI18n } from '@/lib/i18n';
import { type RecapSource } from './create-recap-dialog';
import { sourceName, voiceoverSources, type RecapVoiceover } from './voiceovers';

const SOURCE_TAG = /<\|\s*source\s*:\s*([A-Za-z0-9_.@-]+)\s*\|>/g;

/** The names without the words they all begin with, when something is left of each. */
function distinctNames(names: string[]): string[] {
  if (names.length < 2) return names;
  const words = names.map((name) => name.split(/\s+/));
  let shared = 0;
  while (words.every((list) => list.length > shared + 1 && list[shared] === words[0][shared])) shared += 1;
  return shared ? words.map((list) => list.slice(shared).join(' ')) : names;
}

const chip = 'flex min-w-0 max-w-[14rem] items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-medium transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500';
const idle = 'border-slate-200 bg-white text-slate-700 hover:border-indigo-300 hover:text-indigo-700';
const chosen = 'border-indigo-300 bg-indigo-50 text-indigo-800';

/**
 * The sources a voiceover was written from. A voiceover written part by part
 * tags each part with its source, and a click shows only that source's
 * blocks; without the tags a click opens the source.
 */
export function VoiceoverSourceFilter({ voiceover, sources, filter, onFilter, onShowSource }: {
  voiceover: RecapVoiceover;
  sources: RecapSource[];
  filter: string | null;
  onFilter: (sourceId: string | null) => void;
  onShowSource: (sourceId: string) => void;
}) {
  const { t } = useI18n();
  const linked = voiceoverSources(voiceover, sources);
  const tagged = useMemo(() => new Set([...voiceover.text.matchAll(SOURCE_TAG)].map((match) => match[1])), [voiceover.text]);
  const names = distinctNames(linked.map((source) => sourceName(source, t)));
  if (!linked.length) return <p className="py-1 text-xs italic text-slate-500">{t('its sources were removed')}</p>;
  const filterable = linked.some((source) => tagged.has(source.id));

  return (
    <div className="min-w-0 flex-1">
      <ul aria-label={t('Voiceover sources')} className="flex flex-wrap items-center gap-1.5">
        {filterable && (
          <li>
            <button type="button" aria-pressed={filter === null} onClick={() => onFilter(null)} className={`${chip} ${filter === null ? chosen : idle}`}>
              {t('All sources')}
            </button>
          </li>
        )}
        {linked.map((source, index) => {
          const own = tagged.has(source.id);
          const active = filter === source.id;
          return (
            <li key={source.id} className="min-w-0">
              <button
                type="button"
                aria-pressed={own ? active : undefined}
                title={`${sourceName(source, t)}\n${t(own ? 'Show only the blocks written from this source' : 'Show the source')}`}
                onClick={() => (own ? onFilter(active ? null : source.id) : onShowSource(source.id))}
                className={`${chip} ${active ? chosen : idle}`}
              >
                <span aria-hidden className="grid h-4 min-w-4 shrink-0 place-items-center rounded-full bg-slate-100 px-1 text-[10px] tabular-nums text-slate-600">{index + 1}</span>
                <span className="truncate">{names[index]}</span>
              </button>
            </li>
          );
        })}
      </ul>
      {!filterable && linked.length > 1 && (
        <p className="mt-1 text-xs text-slate-500">{t('The blocks of this voiceover are not marked by source.')}</p>
      )}
    </div>
  );
}
