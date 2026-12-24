'use client';

import { useSyncExternalStore } from 'react';
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';

/** Window width of the compact recorder: the console column alone. */
export const COMPACT_WINDOW_WIDTH = 400;
/** Resize events this soon after our own `setSize` are ours, not the user's. */
const OWN_RESIZE_GRACE_MS = 600;
/** Quiet time after the last manual resize event before the full size returns. */
const MANUAL_RESIZE_SETTLE_MS = 400;

type SavedSize = { width: number; height: number; maximized: boolean };

let compact = false;
let busy = false;
let saved: SavedSize | null = null;
let ownResizeUntil = 0;
let stopWatching: (() => void) | null = null;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useCompactWindow(): boolean {
  return useSyncExternalStore(subscribe, () => compact, () => false);
}

async function restoreSize(target: SavedSize) {
  const window = getCurrentWindow();
  ownResizeUntil = Date.now() + OWN_RESIZE_GRACE_MS;
  await window.setSize(new LogicalSize(target.width, target.height));
  if (target.maximized) await window.maximize();
}

function leaveCompact() {
  stopWatching?.();
  stopWatching = null;
  saved = null;
  compact = false;
  emit();
}

/** A manual resize of the compact window brings the full app back: menu at once, saved size once the drag ends. */
async function watchManualResize() {
  const window = getCurrentWindow();
  let settle: ReturnType<typeof setTimeout> | null = null;
  let target: SavedSize | null = null;
  const unlisten = await window.onResized(() => {
    if (Date.now() < ownResizeUntil) return;
    if (compact) {
      target = saved;
      leaveCompact();
    }
    if (!target) return;
    if (settle) clearTimeout(settle);
    settle = setTimeout(() => {
      const restore = target;
      target = null;
      unlisten();
      if (!restore) return;
      void window.isMaximized()
        .then((maximized) => (maximized ? undefined : restoreSize(restore)))
        .catch(console.error);
    }, MANUAL_RESIZE_SETTLE_MS);
  });
  stopWatching = () => {
    if (!target) unlisten();
  };
}

/** Shrinks the window to the recorder console, remembering the size to restore. */
export async function enterCompactWindow() {
  if (compact || busy) return;
  busy = true;
  try {
    const window = getCurrentWindow();
    const [maximized, size, scale] = await Promise.all([window.isMaximized(), window.innerSize(), window.scaleFactor()]);
    const logical = size.toLogical(scale);
    saved = { width: logical.width, height: logical.height, maximized };
    ownResizeUntil = Date.now() + OWN_RESIZE_GRACE_MS;
    if (maximized) await window.unmaximize();
    await window.setSize(new LogicalSize(COMPACT_WINDOW_WIDTH, logical.height));
    ownResizeUntil = Date.now() + OWN_RESIZE_GRACE_MS;
    compact = true;
    emit();
    await watchManualResize();
  } finally {
    busy = false;
  }
}

/** Restores the size (and maximized state) the window had before compact mode. */
export async function exitCompactWindow() {
  if (!compact || busy) return;
  busy = true;
  try {
    const target = saved ?? { width: 1100, height: 700, maximized: false };
    leaveCompact();
    await restoreSize(target);
  } finally {
    busy = false;
  }
}
