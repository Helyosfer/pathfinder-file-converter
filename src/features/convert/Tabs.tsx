import { useTranslation } from 'react-i18next';
import { TABS, type Tab } from './store';

const paths: Record<Tab, string> = {
  all: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  image: 'M3 4h18v16H3z M3 17l5-5 4 4 4-6 5 6 M9 9a1 1 0 1 1-2 0 1 1 0 1 1 2 0',
  video: 'M2 5h14v14H2z M16 10l6-4v12l-6-4z',
  audio: 'M9 17V5l12-2v12 M9 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M21 15a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  pdf: 'M5 2h9l5 5v15H5z M14 2v6h5 M8 17l4-6 4 6H8z',
  document: 'M4 2h16v20H4z M8 7h8 M8 12h8 M8 17h5',
  gif: 'M6 3h15v14H6z M3 7v14h14 M12 7l5 3-5 3z',
};
export function Tabs({ tab, counts, onSelect }: { tab: Tab; counts: Record<Tab, number>; onSelect: (t: Tab) => void }) {
  const { t } = useTranslation();
  const move = (dir: number) => {
    const i = TABS.indexOf(tab);
    const next = TABS[(i + dir + TABS.length) % TABS.length];
    onSelect(next);
    document.getElementById(`tab-${next}`)?.focus();
  };
  return (
    <div
      role="tablist"
      aria-label={t('tabs.label')}
      className="flex flex-wrap items-stretch gap-x-1"
      onKeyDown={(e) => {
        if (e.key === 'ArrowRight') move(1);
        else if (e.key === 'ArrowLeft') move(-1);
      }}
    >
      {TABS.map((k) => {
        const on = k === tab;
        const empty = counts[k] === 0;
        return (
          <button
            key={k}
            id={`tab-${k}`}
            role="tab"
            type="button"
            aria-selected={on}
            aria-controls="tab-panel"
            tabIndex={on ? 0 : -1}
            onClick={() => onSelect(k)}
            className={`relative flex h-10 shrink-0 cursor-pointer items-center gap-1.5 px-2 sm:px-2.5 text-[13px] font-medium outline-none transition-colors focus-visible:text-text ${
              on ? 'text-text' : empty && counts.all ? 'text-text-3/70 hover:text-text-2' : 'text-text-2 hover:text-text'
            }`}
          >
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none"
              stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round"
              className={on ? 'text-accent-ink' : undefined}>
              <path d={paths[k]} />
            </svg>
            {t(`tabs.${k}`)}
            {counts.all > 0 && <span
              className={`min-w-5 rounded-full px-1.5 text-center text-[11px] leading-[18px] tabular-nums ${
                on ? 'bg-accent/15 text-accent-ink' : empty ? 'text-text-3/60' : 'bg-raised text-text-2'
              }`}
            >
              {counts[k]}
            </span>}
            {on && (
              <span className="absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-accent bg-linear-to-r from-grad-1 via-grad-2 to-grad-3" />
            )}
          </button>
        );
      })}
    </div>
  );
}
