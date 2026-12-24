import React from 'react';

interface AudioLevelMeterProps {
  rmsLevel: number;
  peakLevel: number;
  isActive: boolean;
  deviceName: string;
  className?: string;
  size?: 'small' | 'medium' | 'large';
}

const MIN_DBFS = -60;

const levelToDbfs = (level: number) => level > 0 ? 20 * Math.log10(level) : -Infinity;

const dbfsToMeterPercent = (dbfs: number) => {
  if (!Number.isFinite(dbfs)) return 0;
  return Math.max(0, Math.min(100, ((dbfs - MIN_DBFS) / -MIN_DBFS) * 100));
};

const formatDbfs = (dbfs: number) => {
  if (!Number.isFinite(dbfs)) return '−∞ dBFS';
  return `${Math.round(dbfs).toString().replace('-', '−')} dBFS`;
};

const getLevelColor = (dbfs: number) => {
  if (dbfs < -12) return 'bg-indigo-500';
  if (dbfs < -6) return 'bg-amber-500';
  return 'bg-red-500';
};

export function AudioLevelMeter({
  rmsLevel,
  peakLevel,
  isActive,
  deviceName,
  className = '',
  size = 'medium'
}: AudioLevelMeterProps) {
  const normalizedRms = Math.max(0, Math.min(1, rmsLevel));
  const normalizedPeak = Math.max(0, Math.min(1, peakLevel));
  const rmsDbfs = levelToDbfs(normalizedRms);
  const peakDbfs = levelToDbfs(normalizedPeak);
  const rmsPercent = dbfsToMeterPercent(rmsDbfs);
  const peakPercent = dbfsToMeterPercent(peakDbfs);
  const rmsColor = getLevelColor(rmsDbfs);
  const peakColor = getLevelColor(peakDbfs);

  const sizeClasses = {
    small: { container: 'h-1.5', text: 'text-xs' },
    medium: { container: 'h-2', text: 'text-sm' },
    large: { container: 'h-3', text: 'text-base' },
  };

  const sizes = sizeClasses[size];

  return (
    <div className={`flex items-center gap-3 ${className}`} title={`${deviceName} · RMS ${formatDbfs(rmsDbfs)}, peak ${formatDbfs(peakDbfs)}`}>
      <div className={`relative flex-1 ${sizes.container}`}>
        <div className="h-full w-full overflow-hidden rounded-full bg-slate-100">
          <div
            className={`h-full ${rmsColor} ${isActive ? '' : 'opacity-60'} rounded-full transition-[width] duration-200 ease-out`}
            style={{ width: `${rmsPercent}%` }}
          />
        </div>
        {peakPercent > rmsPercent && (
          <div
            className={`absolute inset-y-0 w-0.5 ${peakColor} transition-[left] duration-200`}
            style={{ left: `${peakPercent}%` }}
          />
        )}
      </div>

      <div className={`${sizes.text} min-w-[4.5rem] text-right font-medium tabular-nums text-slate-500`}>
        {formatDbfs(rmsDbfs)}
      </div>
    </div>
  );
}

interface CompactAudioLevelMeterProps {
  rmsLevel: number;
  peakLevel: number;
  isActive: boolean;
  className?: string;
}

export function CompactAudioLevelMeter({
  rmsLevel,
  peakLevel,
  isActive,
  className = ''
}: CompactAudioLevelMeterProps) {
  const normalizedRms = Math.max(0, Math.min(1, rmsLevel));
  const rmsDbfs = levelToDbfs(normalizedRms);
  const rmsPercent = dbfsToMeterPercent(rmsDbfs);

  return (
    <div className={`flex items-center space-x-1 ${className}`}>
      <div className={`w-1.5 h-1.5 rounded-full ${
        isActive ? 'bg-indigo-500' : 'bg-slate-300'
      }`} />

      <div className="w-8 h-1.5 bg-slate-200 rounded-sm overflow-hidden">
        <div
          className={`h-full ${getLevelColor(rmsDbfs)} transition-all duration-150`}
          style={{ width: `${rmsPercent}%` }}
        />
      </div>
    </div>
  );
}
