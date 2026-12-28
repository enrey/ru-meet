'use client';

import { SummaryLanguageSettings } from '@/components/SummaryLanguageSettings';
import { Switch } from '@/components/ui/switch';
import { useConfig } from '@/contexts/ConfigContext';
import { useI18n } from '@/lib/i18n';

export function SummaryPreferences() {
  const { isAutoSummary, toggleIsAutoSummary } = useConfig();
  const { t } = useI18n();

  return (
    <div className="flex flex-col gap-4">
      <div className="bg-white rounded-lg border border-slate-200 p-6 shadow-sm">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="text-lg font-semibold text-slate-900 mb-2">{t('Auto Summary')}</h3>
            <p className="text-sm text-slate-600">{t('Automatically generate a summary when a meeting ends')}</p>
          </div>
          <Switch checked={isAutoSummary} onCheckedChange={toggleIsAutoSummary} />
        </div>
      </div>

      <SummaryLanguageSettings />
    </div>
  );
}
