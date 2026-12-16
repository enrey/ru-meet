import { useI18n } from '@/lib/i18n';

interface StatusOverlaysProps {
  isProcessing: boolean;
  isSaving: boolean;

  sidebarCollapsed: boolean;
}

interface StatusOverlayProps {
  show: boolean;
  message: string;
  sidebarCollapsed: boolean;
}

function StatusOverlay({ show, message, sidebarCollapsed }: StatusOverlayProps) {
  if (!show) return null;

  return (
    <div className="fixed bottom-4 left-0 right-0 z-10">
      <div
        className="flex justify-center pl-8 transition-[margin] duration-300"
        style={{
          marginLeft: sidebarCollapsed ? '4rem' : '16rem'
        }}
      >
        <div className="w-2/3 max-w-[750px] flex justify-center">
          <div className="bg-white rounded-lg shadow-lg px-4 py-2 flex items-center space-x-2">
            <div className="animate-spin rounded-full h-4 w-4 border-b-2 border-slate-900"></div>
            <span className="text-sm text-slate-700">{message}</span>
          </div>
        </div>
      </div>
    </div>
  );
}

export function StatusOverlays({
  isProcessing,
  isSaving,
  sidebarCollapsed
}: StatusOverlaysProps) {
  const { t } = useI18n();
  return (
    <>
      <StatusOverlay
        show={isProcessing}
        message={t('Finalizing transcription...')}
        sidebarCollapsed={sidebarCollapsed}
      />

      <StatusOverlay
        show={isSaving}
        message={t('Saving transcript...')}
        sidebarCollapsed={sidebarCollapsed}
      />
    </>
  );
}
