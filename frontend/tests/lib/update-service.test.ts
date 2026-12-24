import { afterAll, beforeEach, expect, mock, test } from 'bun:test';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalProcess = { ...await import('@tauri-apps/plugin-process') };
const steps: string[] = [];
let recording: boolean[] = [];
const invoke = mock(async (command: string) => {
  if (command !== 'is_recording') throw new Error(`Unexpected command ${command}`);
  const now = recording.length > 1 ? recording.shift()! : recording[0];
  steps.push(now ? 'recording' : 'idle');
  return now;
});
const relaunch = mock(async () => { steps.push('relaunch'); });

mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
mock.module('@tauri-apps/plugin-process', () => ({ ...originalProcess, relaunch }));

const { UpdateService } = await import('../../src/services/updateService');

type Install = Parameters<InstanceType<typeof UpdateService>['downloadAndInstall']>[0];

function update(install = async () => { steps.push('install'); }) {
  return {
    download: async (onEvent: (event: unknown) => void) => {
      onEvent({ event: 'Started', data: { contentLength: 200 } });
      onEvent({ event: 'Progress', data: { chunkLength: 50 } });
      onEvent({ event: 'Finished' });
      steps.push('download');
    },
    install,
  } as unknown as Install;
}

beforeEach(() => {
  steps.length = 0;
  recording = [false];
});

afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/plugin-process', () => originalProcess);
});

test('installs at once when nothing is being recorded', async () => {
  const service = new UpdateService();
  const waiting = mock(() => {});
  const progress: number[] = [];
  expect(await service.downloadAndInstall(update(), ({ percentage }) => progress.push(percentage), waiting)).toBe(true);
  expect(steps).toEqual(['download', 'idle', 'install', 'relaunch']);
  expect(progress).toEqual([0, 25, 100]);
  expect(waiting).not.toHaveBeenCalled();
});

test('downloads during a recording and installs only after it is saved', async () => {
  const service = new UpdateService();
  recording = [true, true, false];
  const waiting = mock(() => { expect(service.isInstallWaiting()).toBe(true); });
  expect(await service.downloadAndInstall(update(), undefined, waiting)).toBe(true);
  expect(steps).toEqual(['download', 'recording', 'recording', 'idle', 'install', 'relaunch']);
  expect(waiting).toHaveBeenCalledTimes(1);
  expect(service.isInstallWaiting()).toBe(false);
});

test('a cancelled wait installs nothing', async () => {
  const service = new UpdateService();
  recording = [true];
  const cancel = () => { setTimeout(() => service.cancelWaitingInstall(), 10); };
  expect(await service.downloadAndInstall(update(), undefined, cancel)).toBe(false);
  expect(steps).not.toContain('install');
  expect(steps).not.toContain('relaunch');
});

test('a failed install does not restart the app', async () => {
  const service = new UpdateService();
  const failing = update(async () => { throw new Error('no space'); });
  await expect(service.downloadAndInstall(failing)).rejects.toThrow('no space');
  expect(steps).not.toContain('relaunch');
});
