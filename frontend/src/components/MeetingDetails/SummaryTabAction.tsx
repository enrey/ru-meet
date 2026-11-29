'use client';

import { Sparkles } from 'lucide-react';
import { useI18n } from '@/lib/i18n';
import type { MeetingSummaryState } from './MeetingHeader';

export function SummaryTabAction({ summaryState, busy, onCreate }: {
  summaryState: MeetingSummaryState;
  busy: boolean;
  onCreate: () => void;
}) {
  const { t } = useI18n();
  if (busy || (summaryState !== 'none' && summaryState !== 'error')) return null;

  const label = t(summaryState === 'error' ? 'Create the summary again' : 'Create summary');
  return (
    <button
      type="button"
      onClick={onCreate}
      title={label}
      aria-label={label}
      className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-indigo-500 transition-colors hover:bg-indigo-50 hover:text-indigo-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400"
    >
      <Sparkles aria-hidden className="h-4 w-4" />
    </button>
  );
}
