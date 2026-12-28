import { useEffect } from 'react';
import { createPortal } from 'react-dom';
import { MarkdownText } from '@/components/shared/MarkdownText';
import { formatMeetingDate } from '@/lib/clipboard-text';
import type { MarkedTask, SummaryOutline, SummarySection } from '@/lib/summary-outline';
import { useI18n } from '@/lib/i18n';

interface SummaryPrintProps {
  title: string;
  createdAt: string;
  participants: string[];
  intro: string;
  sections: SummaryOutline['sections'];
  tasksFor: (section: SummarySection) => MarkedTask[];
  onClose: () => void;
}

export function SummaryPrint({ title, createdAt, participants, intro, sections, tasksFor, onClose }: SummaryPrintProps) {
  const { t } = useI18n();

  useEffect(() => {
    window.addEventListener('afterprint', onClose);
    const timer = window.setTimeout(() => window.print(), 50);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('afterprint', onClose);
    };
  }, [onClose]);

  return createPortal(
    <article className="summary-print">
      <h1>{title}</h1>
      <p>
        {formatMeetingDate(createdAt)}
        {participants.length > 0 && <><br />{t('Participants')}: {participants.join(', ')}</>}
      </p>
      {intro && <MarkdownText>{intro}</MarkdownText>}
      {sections.map((section) => {
        const tasks = tasksFor(section);
        return (
          <section key={section.id}>
            <h2>{section.title}</h2>
            {tasks.length > 0 ? (
              <ul className="summary-print-tasks">
                {tasks.map((task, index) => (
                  <li key={index}>
                    {task.done ? '☑' : '☐'} {task.text} — {task.owner ?? t('not assigned')}, {task.due ?? t('no deadline')}
                  </li>
                ))}
              </ul>
            ) : <MarkdownText>{section.markdown}</MarkdownText>}
          </section>
        );
      })}
    </article>,
    document.body,
  );
}
