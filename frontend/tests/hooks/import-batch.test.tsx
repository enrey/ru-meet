import { afterAll, expect, mock, test } from 'bun:test';
import { act, create } from 'react-test-renderer';

const originalCore = { ...await import('@tauri-apps/api/core') };
afterAll(() => mock.module('@tauri-apps/api/core', () => originalCore));
const invoke = mock(async (command: string, args: Record<string, unknown>): Promise<unknown> => {
  if (command === 'validate_audio_file_command') {
    if (args.path === 'C:\\rec\\broken.mp3') throw 'No audio track found in file';
    return { path: args.path, filename: 'x', duration_seconds: 60, size_bytes: 1, format: 'MP3' };
  }
  if (command === 'queue_import_audio_command') return (args.sourcePaths as string[]).length;
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
const { useImportBatch } = await import('../../src/hooks/useImportBatch');

test('a broken file is reported and does not stop the others', async () => {
  let batch!: ReturnType<typeof useImportBatch>;
  function Probe() { batch = useImportBatch(); return null; }
  await act(async () => { create(<Probe />); });
  await act(async () => batch.load(['C:\\rec\\a.mp3', 'C:\\rec\\broken.mp3', 'C:\\rec\\b.mp3', 'C:\\rec\\a.mp3']));

  expect(batch.files.map(({ name, error }) => [name, error])).toEqual([
    ['a.mp3', null], ['broken.mp3', 'No audio track found in file'], ['b.mp3', null],
  ]);
  expect(batch.isChecking).toBe(false);

  await act(async () => { expect(await batch.queue(null, 'm', 'p')).toBe(2); });
  expect(invoke).toHaveBeenLastCalledWith('queue_import_audio_command', {
    sourcePaths: ['C:\\rec\\a.mp3', 'C:\\rec\\b.mp3'], language: null, model: 'm', provider: 'p',
  });
});
