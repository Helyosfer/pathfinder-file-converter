import { useTranslation } from 'react-i18next';
import { hue, KindIcon } from '../../ui/kinds';
import { TABS, type Tab } from './store';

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
      className="pf-tabs relative flex shrink-0 items-center gap-0.5 rounded-full p-1"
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
            title={t(`tabs.${k}`)}
            className={`pf-tab ${hue(k)} flex h-7.5 shrink-0 cursor-pointer items-center gap-1.5 rounded-full px-2.5 text-[13px] font-medium outline-none transition-colors focus-visible:ring-2 focus-visible:ring-(--k) ${
              on ? 'text-text' : empty && counts.all ? 'text-text-3 hover:text-text-2' : 'text-text-2 hover:text-text'
            }`}
          >
            <KindIcon kind={k} className={`text-(--k) ${!on && empty && counts.all ? 'opacity-45' : ''}`} />
            {/* Dar pencerede yalnız seçili sekmenin adı yazılır. */}
            <span className={on ? '' : 'max-[800px]:sr-only'}>{t(`tabs.${k}`)}</span>
            {counts.all > 0 && (
              <span className={`text-xs tabular-nums ${empty ? 'sr-only' : on ? 'text-(--k)' : 'text-text-2 max-sm:sr-only'}`}>
                {counts[k]}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
