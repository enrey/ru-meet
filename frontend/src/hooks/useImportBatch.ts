import { useCallback, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { AudioFileInfo } from '@/hooks/useImportAudio';

export interface ImportBatchFile {
  path: string;
  name: string;
  info: AudioFileInfo | null;
  error: string | null;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

export function useImportBatch() {
  const [files, setFiles] = useState<ImportBatchFile[]>([]);
  const requestRef = useRef(0);

  const load = useCallback(async (paths: string[]) => {
    const request = ++requestRef.current;
    const unique = Array.from(new Set(paths));
    setFiles(unique.map((path) => ({ path, name: fileName(path), info: null, error: null })));
    for (const path of unique) {
      let info: AudioFileInfo | null = null;
      let error: string | null = null;
      try {
        info = await invoke<AudioFileInfo>('validate_audio_file_command', { path });
      } catch (reason) {
        error = reason instanceof Error ? reason.message : String(reason);
      }
      if (requestRef.current !== request) return;
      setFiles((current) => current.map((file) => (file.path === path ? { ...file, info, error } : file)));
    }
  }, []);

  const remove = useCallback((path: string) => {
    setFiles((current) => current.filter((file) => file.path !== path));
  }, []);

  const clear = useCallback(() => {
    requestRef.current += 1;
    setFiles([]);
  }, []);

  const queue = useCallback(async (language: string | null, model: string | null, provider: string | null) => {
    const sourcePaths = files.filter((file) => file.info).map((file) => file.path);
    return invoke<number>('queue_import_audio_command', { sourcePaths, language, model, provider });
  }, [files]);

  return {
    files,
    readyCount: files.filter((file) => file.info).length,
    isChecking: files.some((file) => !file.info && !file.error),
    load,
    remove,
    clear,
    queue,
  };
}
