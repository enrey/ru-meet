import { useCallback, useMemo, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronRight, ChevronsDownUp, ChevronsUpDown, Copy, ListChecks, Pencil, Printer } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { MarkdownText } from '@/components/shared/MarkdownText';
import { useSummaryTaskMarks } from '@/hooks/meeting-details/useSummaryTaskMarks';
import {
  isEmptyAnswer,
  parseSummaryOutline,
  readingMinutes,
  tasksClipboardText,
  type SummarySection,
} from '@/lib/summary-outline';
import { summaryListItems } from '@/lib/summary-links';
import { useSummaryLinks } from '@/hooks/meeting-details/useSummaryLinks';
import { useI18n } from '@/lib/i18n';
import { MomentLink, type ShowMoment } from './MomentLink';
import { SummaryPrint } from './SummaryPrint';
import { SummaryTasks } from './SummaryTasks';

interface SummaryReaderProps {
  meetingId: string;
  title: string;
  createdAt: string;
  participants: string[];
  markdown: string;
  onCopy: () => Promise<void>;
  onEdit: () => void;
  onShowMoment: ShowMoment;
}

function Prose({ children, itemEnd }: { children: string; itemEnd: (text: string) => ReactNode }) {
  return (
    <div className="prose prose-slate max-w-none text-slate-800 dark:prose-invert prose-p:my-2 prose-ul:my-2 prose-li:my-1 prose-headings:mb-2 prose-headings:mt-4 prose-headings:text-base">
      <MarkdownText itemEnd={itemEnd}>{children}</MarkdownText>
    </div>
  );
}

export function SummaryReader({ meetingId, title, createdAt, participants, markdown, onCopy, onEdit, onShowMoment }: SummaryReaderProps) {
  const { t } = useI18n();
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [printing, setPrinting] = useState(false);
  const outline = useMemo(() => parseSummaryOutline(markdown), [markdown]);
  const allTasks = useMemo(() => outline.sections.flatMap((section) => section.tasks), [outline]);
  const marks = useSummaryTaskMarks(meetingId, allTasks);
  const linkable = useMemo(
    () => Array.from(new Set([...allTasks.map((task) => task.text), ...summaryListItems(markdown)])),
    [allTasks, markdown],
  );
  const findLink = useSummaryLinks(meetingId, linkable);
  const moment = (text: string): ReactNode => {
    const link = findLink(text);
    return link && <MomentLink link={link} onShow={onShowMoment} />;
  };

  const gist = outline.sections.filter((section) => section.kind === 'gist');
  const taskSections = outline.sections.filter((section) => section.tasks.length > 0);
  const rest = outline.sections.filter((section) => !gist.includes(section) && !taskSections.includes(section));
  const foldable = rest.flatMap((section) => [section.id, ...section.topics.map((topic) => topic.id)]);
  const allClosed = foldable.length > 0 && foldable.every((id) => closed.has(id));

  const tasksFor = (section: SummarySection) =>
    marks.tasks.filter((_, index) => section.tasks.includes(allTasks[index]));

  const toggleFold = (id: string) => setClosed((current) => {
    const next = new Set(current);
    if (!next.delete(id)) next.add(id);
    return next;
  });

  const goTo = (sectionId: string, targetId: string) => {
    setClosed((current) => new Set(Array.from(current).filter((id) => id !== sectionId && id !== targetId)));
    window.requestAnimationFrame(() =>
      document.getElementById(targetId)?.scrollIntoView({ block: 'start', behavior: 'smooth' }));
  };

  const copyTasks = async () => {
    try {
      await navigator.clipboard.writeText(tasksClipboardText(marks.tasks));
      toast.success(t('Tasks copied to clipboard'));
    } catch (error) {
      toast.error(t('Failed to copy tasks'), { description: String(error) });
    }
  };

  const closePrint = useCallback(() => setPrinting(false), []);

  const foldHeading = (id: string, label: string, className: string): ReactNode => (
    <button
      type="button"
      onClick={() => toggleFold(id)}
      aria-expanded={!closed.has(id)}
      className={`-ml-1 flex w-full items-start gap-1.5 rounded-md px-1 py-1 text-left hover:bg-slate-50 ${className}`}
    >
      {closed.has(id)
        ? <ChevronRight className="mt-1 h-4 w-4 shrink-0 text-slate-500" />
        : <ChevronDown className="mt-1 h-4 w-4 shrink-0 text-slate-500" />}
      <span className="min-w-0">{label}</span>
    </button>
  );

  return (
    <div className="mx-auto w-full max-w-3xl">
      <div className="mb-5 flex flex-wrap items-center gap-1 border-b border-slate-200 pb-3">
        <span className="mr-auto text-sm tabular-nums text-slate-500">
          {t('{count} min read', { count: readingMinutes(markdown) })}
        </span>
        <Button variant="ghost" size="sm" onClick={() => void onCopy()}><Copy />{t('Copy')}</Button>
        {marks.tasks.length > 0 && (
          <Button variant="ghost" size="sm" disabled={!marks.ready} onClick={() => void copyTasks()}><ListChecks />{t('Copy tasks')}</Button>
        )}
        {foldable.length > 0 && (
          <Button variant="ghost" size="sm" onClick={() => setClosed(new Set(allClosed ? [] : foldable))}>
            {allClosed ? <ChevronsUpDown /> : <ChevronsDownUp />}
            {allClosed ? t('Expand all') : t('Collapse all')}
          </Button>
        )}
        <Button variant="ghost" size="sm" onClick={() => setPrinting(true)}><Printer />{t('Print / PDF')}</Button>
        <Button variant="outline" size="sm" onClick={onEdit}><Pencil />{t('Edit summary')}</Button>
      </div>

      <div className="space-y-6">
        {outline.intro && <Prose itemEnd={moment}>{outline.intro}</Prose>}

        {gist.map((section) => (
          <section key={section.id} className="rounded-xl border border-indigo-500 bg-indigo-50 px-5 py-4">
            <h2 className="text-lg font-semibold text-slate-900">{section.title}</h2>
            <Prose itemEnd={moment}>{section.markdown}</Prose>
          </section>
        ))}

        {taskSections.map((section, index) => (
          <section key={section.id} className="rounded-xl border border-slate-200 bg-white px-5 py-4">
            <h2 className="mb-1 text-lg font-semibold text-slate-900">{section.title}</h2>
            <SummaryTasks
              tasks={tasksFor(section)}
              lost={index === 0 ? marks.lost : []}
              disabled={!marks.ready}
              moment={moment}
              onToggle={(task) => void marks.toggle(task)}
              onDismiss={(task) => void marks.dismiss(task)}
            />
          </section>
        ))}

        {rest.length > 1 && (
          <nav aria-label={t('Contents')} className="rounded-xl bg-slate-50 px-5 py-4">
            <h2 className="mb-1 text-sm font-semibold text-slate-700">{t('Contents')}</h2>
            <ul className="space-y-0.5 text-sm">
              {rest.map((section) => (
                <li key={section.id}>
                  <button type="button" onClick={() => goTo(section.id, section.id)} className="py-0.5 text-left text-slate-900 hover:underline">
                    {section.title}
                  </button>
                  {section.topics.length > 0 && (
                    <ul className="ml-4">
                      {section.topics.map((topic) => (
                        <li key={topic.id}>
                          <button type="button" onClick={() => goTo(section.id, topic.id)} className="py-0.5 text-left text-slate-600 hover:underline">
                            {topic.title}
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          </nav>
        )}

        {rest.map((section) => (
          <section key={section.id} id={section.id} className="scroll-mt-4">
            <h2>{foldHeading(section.id, section.title, 'text-lg font-semibold text-slate-900')}</h2>
            {!closed.has(section.id) && (section.topics.length > 0 ? (
              <div className="mt-1 space-y-2 pl-5">
                {section.topics.map((topic) => (
                  <div key={topic.id} id={topic.id} className="scroll-mt-4">
                    <h3>{foldHeading(topic.id, topic.title, 'font-semibold text-slate-800')}</h3>
                    {!closed.has(topic.id) && <div className="pl-5"><Prose itemEnd={moment}>{topic.markdown}</Prose></div>}
                  </div>
                ))}
              </div>
            ) : (
              <div className={`pl-5 ${isEmptyAnswer(section.markdown) ? 'text-slate-500' : ''}`}>
                <Prose itemEnd={moment}>{section.markdown}</Prose>
              </div>
            ))}
          </section>
        ))}
      </div>

      {printing && (
        <SummaryPrint
          title={title}
          createdAt={createdAt}
          participants={participants}
          intro={outline.intro}
          sections={[...gist, ...taskSections, ...rest]}
          tasksFor={tasksFor}
          onClose={closePrint}
        />
      )}
    </div>
  );
}
