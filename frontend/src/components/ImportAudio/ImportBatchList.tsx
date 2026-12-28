import { AlertCircle, FileAudio, Loader2, X } from 'lucide-react';
import type { ImportBatchFile } from '@/hooks/useImportBatch';
import { useI18n } from '@/lib/i18n';

interface ImportBatchListProps {
  files: ImportBatchFile[];
  formatDuration: (seconds: number) => string;
  onRemove: (path: string) => void;
}

export function ImportBatchList({ files, formatDuration, onRemove }: ImportBatchListProps) {
  const { t } = useI18n();

  return (
    <div className="space-y-2">
      <ul className="max-h-64 divide-y divide-slate-200 overflow-y-auto rounded-lg border border-slate-200">
        {files.map((file) => (
          <li key={file.path} className="flex items-center gap-3 px-3 py-2">
            {file.error
              ? <AlertCircle className="h-4 w-4 shrink-0 text-red-600" />
              : <FileAudio className="h-4 w-4 shrink-0 text-slate-500" />}
            <div className="min-w-0 flex-1">
              <p className="truncate text-sm font-medium text-slate-900" title={file.path}>{file.name}</p>
              {file.error && <p className="text-xs text-red-700">{t('Will be skipped')}: {file.error}</p>}
            </div>
            {file.info && (
              <span className="shrink-0 text-xs tabular-nums text-slate-500">{formatDuration(file.info.duration_seconds)}</span>
            )}
            {!file.info && !file.error && <Loader2 className="h-4 w-4 shrink-0 animate-spin text-slate-400" />}
            <button
              type="button"
              onClick={() => onRemove(file.path)}
              aria-label={t('Remove {name} from the list', { name: file.name })}
              className="shrink-0 rounded-md p-1 text-slate-500 hover:bg-slate-100 hover:text-slate-900"
            >
              <X className="h-4 w-4" />
            </button>
          </li>
        ))}
      </ul>
      <p className="text-xs text-slate-500">
        {t('Files are processed one by one, each becomes a separate recording named after its file.')}
      </p>
    </div>
  );
}
