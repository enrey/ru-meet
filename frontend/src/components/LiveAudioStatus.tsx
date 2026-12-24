'use client';

import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { AlertTriangle, ChevronDown, Cpu, Headphones, Loader2, Mic, Zap } from 'lucide-react';
import { AudioLevelMeter } from './AudioLevelMeter';
import type { AudioDevice, AudioLevelData, AudioLevelUpdate } from './DeviceSelection';
import { useConfig } from '@/contexts/ConfigContext';
import { configService } from '@/services/configService';
import { normalizeAudioDevicePreferences, stripAudioDeviceSuffix } from '@/lib/audioDevicePreferences';
import { useI18n } from '@/lib/i18n';
import { notifyRecordingSourceMutesChanged } from '@/hooks/useRecordingSourceMutes';

type Devices = { micDevice: string | null; systemDevice: string | null };
type ActiveDevices = { microphone: string | null; system: string | null };
type SourceMutes = { microphone: boolean; system: boolean };
type ActiveProviderStatus = {
  label: string | null;
  fallback_reason: string | null;
  provider_assignments: Array<{ provider: string; node_count: number }>;
  is_live: boolean;
};

/** Peak above which the system endpoint counts as carrying sound at all. */
const SYSTEM_SIGNAL_PEAK = 1e-4;
/** Recording time without any system sound before warning about the endpoint. */
const SYSTEM_SILENCE_WARNING_MS = 10_000;

/** Shows capture health, not browser volume: both values come from active WASAPI/CPAL inputs. */
export function LiveAudioStatus({ recording, devices, alwaysVisible = false, disabled = false }: {
  recording: boolean;
  devices?: Devices;
  alwaysVisible?: boolean;
  disabled?: boolean;
}) {
  const { setSelectedDevices, transcriptModelConfig } = useConfig();
  const { t } = useI18n();
  const [levels, setLevels] = useState<Map<string, AudioLevelData>>(new Map());
  const [activeDevices, setActiveDevices] = useState<ActiveDevices | null>(null);
  const [availableDevices, setAvailableDevices] = useState<AudioDevice[]>([]);
  const [expandedDevice, setExpandedDevice] = useState<'microphone' | 'system' | null>(null);
  const [switching, setSwitching] = useState<'microphone' | 'system' | null>(null);
  const [switchError, setSwitchError] = useState<string | null>(null);
  const [sourceMutes, setSourceMutes] = useState<SourceMutes>({ microphone: false, system: false });
  const [togglingSource, setTogglingSource] = useState<'microphone' | 'system' | null>(null);
  const [providerStatus, setProviderStatus] = useState<ActiveProviderStatus | null>(null);
  const monitoringQueue = useRef<Promise<void>>(Promise.resolve());
  const lastSystemSignalAt = useRef(Date.now());
  const [systemSilent, setSystemSilent] = useState(false);
  const mic = activeDevices?.microphone || stripAudioDeviceSuffix(devices?.micDevice);
  const system = activeDevices?.system || stripAudioDeviceSuffix(devices?.systemDevice);

  useEffect(() => {
    const level = system ? levels.get(system) : undefined;
    if (level && level.peak_level > SYSTEM_SIGNAL_PEAK) {
      lastSystemSignalAt.current = Date.now();
      setSystemSilent(false);
    }
  }, [levels, system]);

  useEffect(() => {
    lastSystemSignalAt.current = Date.now();
    setSystemSilent(false);
    if (!recording || disabled || sourceMutes.system || !system) return;
    const timer = window.setInterval(() => {
      setSystemSilent(Date.now() - lastSystemSignalAt.current >= SYSTEM_SILENCE_WARNING_MS);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [recording, disabled, sourceMutes.system, system]);

  useEffect(() => {
    setLevels(new Map());
    if (!recording) {
      setActiveDevices(null);
    }
    if (disabled || (!recording && !alwaysVisible)) return;
    let cancelled = false;
    let started = false;
    let unlisten: (() => void) | undefined;
    monitoringQueue.current = monitoringQueue.current.then(async () => {
      if (cancelled) return;
      let active: ActiveDevices;
      let mutes: SourceMutes = { microphone: false, system: false };
      if (recording) {
        [active, mutes] = await Promise.all([
          invoke<ActiveDevices>('get_active_recording_devices'),
          invoke<SourceMutes>('get_recording_source_mutes'),
        ]);
      } else {
        const [available, savedMutes] = await Promise.all([
          invoke<AudioDevice[]>('get_audio_devices'),
          invoke<SourceMutes>('get_recording_source_mutes'),
        ]);
        mutes = savedMutes;
        if (cancelled) return;
        setAvailableDevices(available);
        active = {
          microphone: stripAudioDeviceSuffix(devices?.micDevice) || available.find(device => device.device_type === 'Input')?.name || null,
          system: stripAudioDeviceSuffix(devices?.systemDevice) || available.find(device => device.device_type === 'Output')?.name || null,
        };
      }
      if (cancelled) return;
      setActiveDevices(active);
      setSourceMutes(mutes);
      notifyRecordingSourceMutesChanged(mutes);
      const names = [active.microphone, active.system].filter((item): item is string => Boolean(item));
      unlisten = await listen<AudioLevelUpdate>('audio-levels', ({ payload }) => {
        if (!cancelled) setLevels(new Map(payload.levels.map(level => [level.device_name, level])));
      });
      if (cancelled) { unlisten(); unlisten = undefined; return; }
      if (names.length) {
        await invoke('start_audio_level_monitoring', { deviceNames: names });
        started = true;
      }
    }).catch(console.error);
    return () => {
      cancelled = true;
      unlisten?.();
      monitoringQueue.current = monitoringQueue.current.then(async () => {
        unlisten?.();
        if (started) await invoke('stop_audio_level_monitoring');
      }).catch(console.error);
    };
  }, [recording, alwaysVisible, disabled, devices?.micDevice, devices?.systemDevice]);

  useEffect(() => {
    if (!recording || transcriptModelConfig.provider !== 'gigaam') {
      setProviderStatus(null);
      return;
    }

    let disposed = false;
    const refreshProviderStatus = async () => {
      try {
        const status = await invoke<ActiveProviderStatus>('gigaam_get_active_provider');
        if (!disposed) setProviderStatus(status);
      } catch {
      }
    };

    void refreshProviderStatus();
    const interval = window.setInterval(refreshProviderStatus, 3000);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [recording, transcriptModelConfig.provider]);

  useEffect(() => {
    if (!expandedDevice || availableDevices.length) return;
    invoke<AudioDevice[]>('get_audio_devices')
      .then(setAvailableDevices)
      .catch((error) => setSwitchError(t('Could not load devices: {error}', { error: String(error) })));
  }, [recording, expandedDevice, availableDevices.length]);

  const switchDevice = async (kind: 'microphone' | 'system', nextName: string) => {
    setExpandedDevice(null);
    setSwitching(kind);
    setSwitchError(null);
    try {
      if (!recording) {
        const selected = normalizeAudioDevicePreferences({
          micDevice: kind === 'microphone' ? nextName : devices?.micDevice ?? null,
          systemDevice: kind === 'system' ? nextName : devices?.systemDevice ?? null,
        });
        await configService.saveRecordingDevicePreferences(selected);
        setSelectedDevices(selected);
        return;
      }
      if (kind === 'microphone') {
        await invoke('switch_recording_microphone', { micDeviceName: nextName });
      } else {
        await invoke('switch_recording_system_audio', { systemDeviceName: nextName });
      }
      const next = await invoke<ActiveDevices>('get_active_recording_devices');
      setActiveDevices(next);
      const selected = normalizeAudioDevicePreferences({
        micDevice: next.microphone,
        systemDevice: next.system,
      });
      setSelectedDevices(selected);
      await configService.saveRecordingDevicePreferences(selected);
    } catch (error) {
      setSwitchError(t(kind === 'microphone' ? 'Could not switch microphone: {error}' : 'Could not switch system audio: {error}', { error: String(error) }));
    } finally {
      setSwitching(null);
    }
  };

  const toggleSource = async (kind: 'microphone' | 'system') => {
    setExpandedDevice(null);
    setTogglingSource(kind);
    setSwitchError(null);
    try {
      const mutes = await invoke<SourceMutes>('set_recording_source_muted', {
        source: kind,
        muted: !sourceMutes[kind],
      });
      setSourceMutes(mutes);
      notifyRecordingSourceMutesChanged(mutes);
    } catch (error) {
      setSwitchError(t(
        kind === 'microphone'
          ? (sourceMutes[kind] ? 'Could not enable microphone: {error}' : 'Could not mute microphone: {error}')
          : (sourceMutes[kind] ? 'Could not enable system audio: {error}' : 'Could not mute system audio: {error}'),
        { error: String(error) },
      ));
    } finally {
      setTogglingSource(null);
    }
  };

  if (!recording && !alwaysVisible) return null;
  const row = (kind: 'microphone' | 'system', label: string, name: string | null, options: AudioDevice[]) => {
    const level = name ? levels.get(name) : undefined;
    const isExpanded = expandedDevice === kind;
    const isMuted = sourceMutes[kind];
    const SourceIcon = kind === 'microphone' ? Mic : Headphones;
    return <div className="space-y-2.5 rounded-xl border border-slate-200 bg-white p-3" key={label}>
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => toggleSource(kind)}
          disabled={disabled || togglingSource !== null}
          className={`relative grid h-7 w-7 shrink-0 place-items-center rounded-md border transition-colors enabled:cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:cursor-default disabled:opacity-50 ${isMuted ? 'border-slate-200 bg-slate-100 text-slate-400 enabled:hover:text-slate-700' : 'border-indigo-600 bg-indigo-50 text-slate-900 enabled:hover:bg-indigo-100'}`}
          aria-pressed={!isMuted}
          aria-label={isMuted ? t('Enable {source}', { source: label }) : t('Mute {source}', { source: label })}
          title={isMuted ? t('Enable {source}', { source: label }) : t('Mute {source}', { source: label })}
        >
          {togglingSource === kind ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : <SourceIcon className="h-3.5 w-3.5" aria-hidden="true" />}
          {isMuted && <span className="absolute left-1/2 top-1/2 h-0.5 w-[18px] -translate-x-1/2 -translate-y-1/2 -rotate-45 rounded-full bg-red-500" aria-hidden="true" />}
        </button>
        <span className="text-sm font-semibold text-slate-900">{label}</span>
        {isMuted && <span className="ml-auto text-xs text-slate-500">{t('Off')}</span>}
      </div>
      <button
        type="button"
        onClick={() => setExpandedDevice(isExpanded ? null : kind)}
        disabled={disabled || switching !== null}
        className="flex w-full items-center justify-between gap-2 rounded-md border border-slate-200 bg-slate-50 px-2.5 py-1.5 text-left text-sm text-slate-700 transition-colors enabled:hover:border-slate-400 disabled:opacity-60"
        aria-expanded={isExpanded}
      >
        <span className="truncate">{name || t('Default device')}</span>
        <ChevronDown className={`h-4 w-4 shrink-0 text-slate-500 transition-transform ${isExpanded ? 'rotate-180' : ''}`} />
      </button>
      {isExpanded && <div>
        <div className="max-h-48 overflow-y-auto rounded-md border border-slate-200 bg-white p-1">
          {options.map((device) => <button
            key={device.name}
            type="button"
            disabled={disabled || switching !== null}
            onClick={() => switchDevice(kind, device.name)}
            className={`block w-full rounded px-2 py-1.5 text-left text-sm hover:bg-slate-100 disabled:opacity-50 ${device.name === name ? 'bg-indigo-50 font-medium text-slate-900' : 'text-slate-700'}`}
          >{device.name}</button>)}
        </div>
      </div>}
      {switching === kind && <p className="flex items-center gap-1 text-xs text-slate-500"><Loader2 className="h-3.5 w-3.5 animate-spin" /> {t('Switching…')}</p>}
      <AudioLevelMeter
        rmsLevel={isMuted ? 0 : level?.rms_level || 0}
        peakLevel={isMuted ? 0 : level?.peak_level || 0}
        isActive={!isMuted && (level?.is_active || false)}
        deviceName={name || label}
        size="small"
      />
      {kind === 'system' && systemSilent && !isExpanded && <button
        type="button"
        onClick={() => setExpandedDevice('system')}
        className="flex w-full items-start gap-2 rounded-md border border-red-200 bg-red-50 p-2 text-left text-xs text-red-700 hover:bg-red-100"
        role="alert"
      >
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-red-600" aria-hidden="true" />
        <span>
          <span className="block font-semibold">{t('No sound on {device}', { device: name || t('Default device') })}</span>
          <span className="block text-red-600/80">{t('If you hear the call elsewhere, choose that output device')}</span>
        </span>
      </button>}
    </div>;
  };
  const inputs = availableDevices.filter((device) => device.device_type === 'Input');
  const outputs = availableDevices.filter((device) => device.device_type === 'Output');
  const providerLabel = providerStatus?.is_live ? providerStatus.label : null;
  const providerAssignments = providerStatus?.provider_assignments
    .map(({ provider, node_count }) => t('{provider}: {count} operations', { provider, count: node_count }))
    .join('\n');
  const isAccelerated = providerLabel?.startsWith('GPU') || providerLabel?.startsWith('CoreML');
  return <section className="space-y-2" aria-live="polite" aria-label={t('Live capture signal')}>
    <div className="flex items-center justify-between gap-2">
      <h2 className="text-xs font-semibold uppercase tracking-wider text-slate-500">{t('Live capture signal')}</h2>
      {recording && transcriptModelConfig.provider === 'gigaam' && <span
        className={`flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs font-medium ${
          isAccelerated
            ? 'border-indigo-300 bg-indigo-50 text-indigo-800'
            : 'border-slate-200 bg-white text-slate-500'
        }`}
        title={
          !providerLabel
            ? t('Detecting the active GigaAM execution mode…')
            : [
                providerLabel.includes('+ CPU')
                  ? t('ONNX Runtime split the graph between {provider} and CPU', { provider: providerLabel.replace(' + CPU', '') })
                  : isAccelerated
                  ? t('All reported graph operations are assigned to {provider}', { provider: providerLabel })
                  : providerStatus?.fallback_reason || t('All reported graph operations are assigned to {provider}', { provider: 'CPU' }),
                providerAssignments,
              ].filter(Boolean).join('\n')
        }
      >
        {isAccelerated
          ? <Zap className="h-3 w-3" aria-hidden="true" />
          : <Cpu className="h-3 w-3" aria-hidden="true" />}
        {providerLabel ?? t('Detecting…')}
      </span>}
    </div>
    {row('microphone', t('Microphone'), mic, inputs)}
    {row('system', t('System audio'), system, outputs)}
    {switchError && <p className="text-xs text-red-600">{switchError}</p>}
  </section>;
}
