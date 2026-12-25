import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { EbookChapters, EbookLayout } from '../../lib/ipc';
import { betterLayout, LAYOUTS } from './ebook';

/** Kitabın nerelerden bölüneceği: solda seçenekler ve kaç bölüm verdikleri, sağda seçilenin listesi. */
export function Chapters({
  value,
  found,
  error,
  onChange,
  className,
}: {
  value: EbookLayout;
  /** `null`: belge okunuyor. */
  found: Record<EbookLayout, EbookChapters> | null;
  error: string | null;
  onChange: (v: EbookLayout) => void;
  className?: string;
}) {
  const { t } = useTranslation();
  const [heading, group] = [useId(), useId()];
  const better = found && betterLayout(value, found);
  const tip = better && t('ebook.better', { name: t(`ebook.layout.${better}`), count: found[better].count });
  return (
    <section aria-labelledby={heading} className={className}>
      <h3 id={heading} className="mb-1 text-xs font-medium text-text-2">
        {t('ebook.chapters')}
      </h3>
      <div className="flex gap-3">
        <div
          role="radiogroup"
          aria-labelledby={heading}
          className="flex shrink-0 flex-col gap-0.5 rounded-lg border border-line-2 bg-bg p-1 w-45 sm:w-47"
        >
          {LAYOUTS.map((l) => {
            const on = l === value;
            const count = found?.[l].count;
            return (
              // `relative`: gizli düğme satırın içinde kalır, pencereyi taşırmaz.
              <label
                key={l}
                className={`relative flex h-8 cursor-pointer items-center gap-2 rounded-md px-3 text-[13px] has-focus-visible:ring-2 has-focus-visible:ring-accent/70 ${
                  on
                    ? 'bg-raised font-semibold text-text shadow-[inset_3px_0_0_var(--k)] ring-1 ring-line-2'
                    : 'text-text-2 hover:text-text'
                }`}
              >
                <input
                  type="radio"
                  name={group}
                  value={l}
                  checked={on}
                  onChange={() => onChange(l)}
                  className="sr-only"
                  aria-label={t(`ebook.layout.${l}`)}
                />
                <span className="flex-1 truncate">{t(`ebook.layout.${l}`)}</span>
                {l !== 'single' && count !== undefined && (
                  <span className="text-xs font-normal text-text-3 tabular-nums">{count || t('ebook.none')}</span>
                )}
              </label>
            );
          })}
        </div>
        <Found layout={value} list={found?.[value] ?? null} tip={tip} error={error} />
      </div>
    </section>
  );
}

function Found({
  layout,
  list,
  tip,
  error,
}: {
  layout: EbookLayout;
  list: EbookChapters | null;
  /** Daha çok bölüm bulan seçenek varsa onu söyleyen cümle. */
  tip: string | null;
  error: string | null;
}) {
  const { t } = useTranslation();
  if (error) {
    return (
      <p role="alert" className="min-w-0 flex-1 text-xs leading-relaxed text-danger">
        {t(`errors.${error}`, { defaultValue: t('errors.internal') })}
      </p>
    );
  }
  if (!list) return <p className="min-w-0 flex-1 text-xs text-text-3">{t('ebook.reading')}</p>;

  const empty = list.count === 0;
  const hint = !empty || layout === 'single'
    ? t(`ebook.hint.${layout}`)
    : t(layout === 'pageBreaks' ? 'ebook.empty.pageBreaks' : 'ebook.empty.headings');
  const base = Math.min(...list.items.map((c) => c.level));
  const rest = list.count - list.items.length;
  return (
    <div className="flex h-44 min-w-0 flex-1 flex-col">
      <div aria-live="polite" className="text-xs leading-snug">
        {!empty && <p className="text-[13px] font-semibold text-text">{t('ebook.count', { count: list.count })}</p>}
        <p className={empty ? 'text-text-2' : 'text-text-3'}>{hint}</p>
        {tip && <p className="mt-1.5 font-medium text-(--k)">{tip}</p>}
      </div>
      {!empty && (
        <ol tabIndex={0} aria-label={t('ebook.chapters')} className="mt-2 min-h-0 flex-1 overflow-y-auto border-t border-line pt-1.5 pr-2.5 text-[13px] text-text outline-none focus-visible:ring-2 focus-visible:ring-accent/70">
          {list.items.map((c, i) => (
            <li key={i} dir="auto" className="truncate py-0.5 text-start" title={c.title} style={{ paddingInlineStart: Math.min(c.level - base, 3) * 12 }}>
              {c.title}
            </li>
          ))}
          {rest > 0 && <li className="py-0.5 text-xs text-text-3">{t('ebook.more', { count: rest })}</li>}
        </ol>
      )}
    </div>
  );
}
