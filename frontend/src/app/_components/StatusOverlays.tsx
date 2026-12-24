import { useI18n } from '@/lib/i18n';

interface StatusOverlaysProps {
  isProcessing: boolean;
  isSaving: boolean;
}

interface StatusOverlayProps {
  show: boolean;
  message: string;
}

function StatusOverlay({ show, message }: StatusOverlayProps) {
  if (!show) return null;

  return (
    <div className="pointer-events-none absolute inset-x-0 bottom-4 z-10 flex justify-center">
      <div role="status" className="flex items-center gap-2 rounded-lg border border-slate-200 bg-white px-4 py-2 shadow-lg">
        <div className="h-4 w-4 animate-spin rounded-full border-2 border-slate-300 border-t-slate-900"></div>
        <span className="text-sm text-slate-700">{message}</span>
      </div>
    </div>
  );
}

export function StatusOverlays({
  isProcessing,
  isSaving,
}: StatusOverlaysProps) {
  const { t } = useI18n();
  return (
    <>
      <StatusOverlay
        show={isProcessing}
        message={t('Finalizing transcription...')}
      />

      <StatusOverlay
        show={isSaving}
        message={t('Saving transcript...')}
      />
    </>
  );
}
