import type { ReactNode } from 'react';
import { RecapsLibraryProvider } from './recaps-library';

export default function LectureRecapsLayout({ children }: { children: ReactNode }) {
  return <RecapsLibraryProvider>{children}</RecapsLibraryProvider>;
}
