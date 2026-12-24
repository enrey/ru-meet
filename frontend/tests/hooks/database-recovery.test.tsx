import { afterAll, afterEach, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalProcess = { ...await import('@tauri-apps/plugin-process') };
const originalUpdater = { ...await import('@tauri-apps/plugin-updater') };
const invoke = mock(async (_command: string, _args?: unknown) => undefined);
const relaunch = mock(async () => undefined);
const download = mock(async () => undefined);
const install = mock(async () => undefined);
const check = mock(async (): Promise<{ available: boolean; download: typeof download; install: typeof install } | null> => ({
  available: true,
  download,
  install,
}));

mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
mock.module('@tauri-apps/plugin-process', () => ({ ...originalProcess, relaunch }));
mock.module('@tauri-apps/plugin-updater', () => ({ ...originalUpdater, check }));

const { DatabaseRecovery } = await import('../../src/components/DatabaseRecovery');
const incompatible = { kind: 'incompatible_schema', migration: 20261202000000 } as const;
let view: ReactTestRenderer;

afterEach(async () => {
  await act(async () => { view?.unmount(); });
  check.mockClear();
  download.mockClear();
  install.mockClear();
  relaunch.mockClear();
  invoke.mockClear();
});

afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/plugin-process', () => originalProcess);
  mock.module('@tauri-apps/plugin-updater', () => originalUpdater);
});

test('installs an update and relaunches the installed app on schema mismatch', async () => {
  await act(async () => { view = create(<DatabaseRecovery error={incompatible} />); });
  await act(async () => { await view.root.findAllByType('button')[0].props.onClick(); });

  expect(check).toHaveBeenCalledTimes(1);
  expect(download).toHaveBeenCalledTimes(1);
  expect(install).toHaveBeenCalledTimes(1);
  expect(relaunch).toHaveBeenCalledTimes(1);
  expect(invoke.mock.calls.map(([command]) => command)).toEqual(['is_recording']);
});

test('keeps recovery available when a newer update has not been published', async () => {
  check.mockResolvedValueOnce(null);
  await act(async () => { view = create(<DatabaseRecovery error={incompatible} />); });
  await act(async () => { await view.root.findAllByType('button')[0].props.onClick(); });

  expect(download).not.toHaveBeenCalled();
  expect(relaunch).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
  expect(view.root.findAllByType('button')[0].props.disabled).toBe(false);
  await act(async () => { await view.root.findAllByType('button')[1].props.onClick(); });
  expect(invoke).toHaveBeenCalledWith('open_database_folder');
});
