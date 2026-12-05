import { getIntlLocale, type TranslateFn } from '@/lib/i18n';

export interface DateGroup<T> {
  label: string;
  items: T[];
}

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

/** Newest-first items bucketed into Today / Yesterday / Last 7 days / month. */
export function groupByDate<T extends { createdAt: string }>(items: T[], t: TranslateFn, now = new Date()): DateGroup<T>[] {
  const today = startOfDay(now);
  const day = 24 * 60 * 60 * 1000;
  const monthFormat = new Intl.DateTimeFormat(getIntlLocale(), { month: 'long', year: 'numeric' });
  const groups: DateGroup<T>[] = [];

  for (const item of items) {
    const created = new Date(item.createdAt);
    const createdDay = startOfDay(created);
    let label: string;
    if (createdDay >= today) label = t('Today');
    else if (createdDay >= today - day) label = t('Yesterday');
    else if (createdDay >= today - 6 * day) label = t('Last 7 days');
    else {
      const month = monthFormat.format(created);
      label = month.charAt(0).toUpperCase() + month.slice(1);
    }

    const last = groups[groups.length - 1];
    if (last?.label === label) last.items.push(item);
    else groups.push({ label, items: [item] });
  }
  return groups;
}
