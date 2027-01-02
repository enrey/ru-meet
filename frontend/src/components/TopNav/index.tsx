'use client';

import React from 'react';
import { Moon, Settings, Sun, Unplug } from 'lucide-react';
import { usePathname, useRouter } from 'next/navigation';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscriptRecoveryDialog } from '@/contexts/TranscriptRecoveryContext';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { useTasks } from '@/contexts/TasksContext';
import { useI18n } from '@/lib/i18n';
import { setTheme, useTheme } from '@/lib/theme';
import { formatRecordingClock } from '@/lib/recordingClock';
import { RecordingHeaderControl } from '@/components/RecordingHeaderControl';
import { SystemMonitor } from '@/components/SystemMonitor';
import Logo from '../Logo';
import { exitCompactWindow, useCompactWindow } from '@/lib/compactWindow';

interface TabProps {
  label: string;
  active: boolean;
  onClick: () => void;
  trailing?: React.ReactNode;
  title?: string;
}

function Tab({ label, active, onClick, trailing, title }: TabProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      aria-current={active ? 'page' : undefined}
      className={`inline-flex h-9 shrink-0 items-center gap-2 rounded-lg border px-3 text-sm font-semibold transition-colors duration-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
        active
          ? 'border-indigo-600 bg-indigo-50 text-slate-900 dark:bg-slate-100 dark:text-indigo-600'
          : 'border-transparent text-slate-600 hover:border-slate-200 hover:bg-white hover:text-slate-900'
      }`}
    >
      <span>{label}</span>
      {trailing}
    </button>
  );
}

function Count({ value, tone = 'muted' }: { value: number; tone?: 'muted' | 'alert' }) {
  return (
    <span className={`min-w-5 rounded px-1 text-center text-xs font-semibold tabular-nums ${tone === 'alert' ? 'bg-red-100 text-red-700' : 'bg-slate-100 text-slate-500'}`}>
      {value}
    </span>
  );
}

function IconButton({ label, onClick, children, className = '' }: { label: string; onClick: (event: React.MouseEvent<HTMLButtonElement>) => void; children: React.ReactNode; className?: string }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onClick={onClick}
          aria-label={label}
          className={`relative grid h-9 w-9 shrink-0 place-items-center rounded-lg border border-slate-200 bg-white text-slate-700 transition-colors hover:border-slate-400 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${className}`}
        >
          {children}
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom">{label}</TooltipContent>
    </Tooltip>
  );
}

/** App frame: brand, section tabs, recording control and app actions in one top bar. */
export default function TopNav() {
  const router = useRouter();
  const pathname = usePathname() ?? '/';
  const { t } = useI18n();
  const { meetings } = useSidebar();
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const theme = useTheme();
  const { startPreview: previewOnboarding } = useOnboarding();
  const { recoverableCount, openRecoveryDialog } = useTranscriptRecoveryDialog();
  const tasks = useTasks();
  const pendingTasks = tasks.tasks.filter(task => !task.finishedAt).length;
  const failedTasks = tasks.tasks.filter(task => task.status === 'failed').length;
  const tasksRunning = tasks.tasks.some(task => task.status === 'running');
  const compact = useCompactWindow();

  React.useEffect(() => {
    if (compact && pathname !== '/') void exitCompactWindow().catch(console.error);
  }, [compact, pathname]);

  return (
    <header className="flex h-14 shrink-0 items-center gap-4 border-b border-slate-200 bg-white px-4">
      <Logo />

      <nav aria-label={t('Main navigation')} className={`min-w-0 items-center gap-1 overflow-x-auto ${compact ? 'hidden' : 'flex'}`}>
        <Tab
          label={t('Recorder')}
          active={pathname === '/'}
          onClick={() => router.push('/')}
          trailing={isRecording && (
            <span className={`inline-flex items-center gap-1 text-xs tabular-nums ${isPaused ? 'text-amber-700' : 'text-red-600'}`}>
              <span aria-hidden className={`h-1.5 w-1.5 rounded-full ${isPaused ? 'bg-amber-500' : 'bg-red-500'}`} />
              {formatRecordingClock(activeDuration)}
            </span>
          )}
        />
        <Tab
          label={t('Meetings')}
          active={pathname === '/meetings' || pathname.startsWith('/meeting-details')}
          onClick={() => router.push('/meetings')}
          trailing={meetings.length > 0 && <Count value={meetings.length} />}
        />
        <Tab
          label={t('Promised')}
          active={pathname === '/promises'}
          onClick={() => router.push('/promises')}
        />
        <Tab
          label={t('Lecture recaps')}
          active={pathname.startsWith('/lecture-recaps')}
          onClick={() => router.push('/lecture-recaps')}
        />
        <Tab
          label={t('Voices')}
          active={pathname === '/voices'}
          onClick={() => router.push('/voices')}
        />
        <Tab
          label={t('Tasks')}
          active={pathname === '/tasks'}
          onClick={() => router.push('/tasks')}
          title={tasks.recordingPaused && pendingTasks > 0 ? t('Paused for recording') : failedTasks > 0 ? t('Needs attention: {count}', { count: failedTasks }) : undefined}
          trailing={failedTasks > 0
            ? <Count value={failedTasks} tone="alert" />
            : pendingTasks > 0 && (
              <span className="inline-flex items-center gap-1">
                {tasksRunning && <span aria-hidden className="h-1.5 w-1.5 rounded-full bg-indigo-500 motion-safe:animate-pulse" />}
                <Count value={pendingTasks} />
              </span>
            )}
        />
      </nav>

      <div className="ml-auto flex shrink-0 items-center gap-2">
        {!compact && recoverableCount > 0 && (
          <IconButton
            label={`${t('Interrupted Meetings')}: ${recoverableCount}`}
            onClick={openRecoveryDialog}
            className="!border-amber-300 !bg-amber-50 !text-amber-700"
          >
            <Unplug className="h-4 w-4" />
            <span className="absolute -right-1.5 -top-1.5 grid h-4 min-w-4 place-items-center rounded-full bg-amber-500 px-1 text-[10px] font-bold leading-none text-white">
              {recoverableCount}
            </span>
          </IconButton>
        )}
        <RecordingHeaderControl />
        {!compact && (
          <>
        <SystemMonitor />
        <IconButton
          label={theme === 'dark' ? t('Light theme') : t('Dark theme')}
          onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
        >
          {theme === 'dark' ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
        </IconButton>
        <IconButton
          label={t('Settings')}
          onClick={(event) => (event.shiftKey ? previewOnboarding() : router.push('/settings'))}
          className={pathname === '/settings' ? '!border-indigo-600 !bg-indigo-50 !text-slate-900 dark:!bg-slate-100 dark:!text-indigo-600' : ''}
        >
          <Settings className="h-4 w-4" />
        </IconButton>
          </>
        )}
      </div>
    </header>
  );
}
