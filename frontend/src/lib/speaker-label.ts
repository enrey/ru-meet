import { translate, type TranslateFn } from '@/lib/i18n';

const DEFAULT_LABEL = /^Speaker (\d+)$/;
const OTHERS_LABEL = 'Others';

export function speakerDisplayName(speaker: string, t: TranslateFn = translate): string {
  if (speaker === OTHERS_LABEL) return t('Others');
  const match = DEFAULT_LABEL.exec(speaker);
  return match ? t('Speaker {number}', { number: match[1] }) : speaker;
}

export function isDefaultSpeakerLabel(speaker: string): boolean {
  return speaker === OTHERS_LABEL || DEFAULT_LABEL.test(speaker);
}
