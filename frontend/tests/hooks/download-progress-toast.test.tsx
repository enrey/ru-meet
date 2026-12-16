import { afterAll, afterEach, expect, mock, test } from 'bun:test';
import type { ReactElement } from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalEvent = { ...await import('@tauri-apps/api/event') };
const originalSonner = { ...await import('sonner') };
const listeners = new Map<string, (event: { payload: unknown }) => void>();
let renderToast: () => ReactElement;
const invoke = mock(async (command: string, _args: unknown) =>
  command === 'parakeet_cancel_download' ? 'cancelled' : undefined,
);
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
mock.module('@tauri-apps/api/event', () => ({
  ...originalEvent,
  listen: async (name: string, callback: (event: { payload: unknown }) => void) => {
    listeners.set(name, callback);
    return () => listeners.delete(name);
  },
}));
mock.module('sonner', () => ({
  toast: {
    custom: (render: () => ReactElement) => { renderToast = render; },
    error: mock(),
  },
}));

const { DownloadProgressToastProvider } = await import('../../src/components/shared/DownloadProgressToast');
let provider: ReactTestRenderer;
let notification: ReactTestRenderer;

afterEach(async () => {
  await act(async () => {
    provider?.unmount();
    notification?.unmount();
  });
  invoke.mockClear();
});

afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/api/event', () => originalEvent);
  mock.module('sonner', () => originalSonner);
});

test.each([
  {
    event: 'builtin-ai-download-progress',
    payload: { model: 'qwen3.5:4b', progress: 40, status: 'downloading' },
    command: 'builtin_ai_cancel_download',
    modelName: 'qwen3.5:4b',
  },
  {
    event: 'parakeet-model-download-progress',
    payload: { modelName: 'parakeet-tdt-0.6b-v3-int8', progress: 40, status: 'downloading' },
    command: 'parakeet_cancel_download',
    modelName: 'parakeet-tdt-0.6b-v3-int8',
  },
])('cancels the model behind $event', async ({ event, payload, command, modelName }) => {
  await act(async () => { provider = create(<DownloadProgressToastProvider />); });
  await act(async () => { listeners.get(event)!({ payload }); });
  await act(async () => { notification = create(renderToast()); });

  const cancel = notification.root.findByType('button');
  await act(async () => { await cancel.props.onClick(); });
  expect(invoke).toHaveBeenCalledWith(command, { modelName });

  await act(async () => { listeners.get(event)!({ payload: { ...payload, progress: 100 } }); });
  await act(async () => { notification.update(renderToast()); });
  expect(notification.root.findByType('button').props.disabled).toBe(true);

  await act(async () => { listeners.get(event)!({ payload: { ...payload, status: 'cancelled' } }); });
  await act(async () => { notification.update(renderToast()); });
  expect(notification.root.findAllByType('button')).toHaveLength(0);
});
