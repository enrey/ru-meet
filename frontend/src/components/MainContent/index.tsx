'use client';

import React from 'react';
import { DockedMeetingPlayer } from '@/components/DockedMeetingPlayer';
import { MeetingPlayerProvider } from '@/contexts/MeetingPlaybackContext';

interface MainContentProps {
  children: React.ReactNode;
}

const MainContent: React.FC<MainContentProps> = ({ children }) => (
  <main className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-slate-50">
    <MeetingPlayerProvider>
      <DockedMeetingPlayer />
      <div className="min-h-0 w-full min-w-0 max-w-full flex-1 overflow-hidden">
        {children}
      </div>
    </MeetingPlayerProvider>
  </main>
);

export default MainContent;
