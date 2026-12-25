import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { Format, Suggestion } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dropdown } from '../../ui/Dropdown';
import { DotsIcon } from '../../ui/icons';

/**
 * Öne çıkan hedefler düğme olarak; kalanlar "⋯" menüsünde. `highlight` (etkin profilin hedefi)
 * vurgulanır, menüdeyse öne alınır.
 */
export function TargetButtons({
  targets,
  onPick,
  label,
  highlight,
  attached,
}: {
  targets: Suggestion[];
  onPick: (t: Suggestion) => void;
  /** Ekran okuyucu için grup adı. */
  label: string;
  highlight?: Format | null;
  /** Bir hedef düğmesine bitişik ikinci düğme (ör. EPUB'un ayarları). */
  attached?: Partial<Record<Format, ReactNode>>;
}) {
  const { t } = useTranslation();
  const shown = targets.filter((s) => s.top || s.format === highlight);
  const rest = targets.filter((s) => !shown.includes(s));

  return (
    <div role="group" aria-label={label} className="flex items-center gap-1">
      {shown.map((s) => (
        <span key={s.format} className="flex">
          <Button
            variant="target"
            className={attached?.[s.format] ? 'rounded-r-none' : ''}
            onClick={() => onPick(s)}
            aria-current={s.format === highlight ? 'true' : undefined}
            title={s.format === highlight ? t('profile.highlight') : undefined}
          >
            {s.label}
          </Button>
          {attached?.[s.format]}
        </span>
      ))}
      {rest.length > 0 && (
        <Dropdown
          label={t('row.more')}
          className="grid min-w-40 grid-cols-3 gap-1"
          trigger={(p) => (
            <Button
              ref={p.ref}
              variant="icon"
              aria-label={t('row.more')}
              title={t('row.more')}
              aria-expanded={p.open}
              aria-haspopup="menu"
              onClick={p.toggle}
              className={p.open ? 'bg-raised text-text' : ''}
            >
              <DotsIcon />
            </Button>
          )}
        >
          {(close) =>
            rest.map((s) => (
              <button
                key={s.format}
                role="menuitem"
                type="button"
                className="cursor-pointer rounded-md px-2.5 py-1.5 text-center text-[12px] font-semibold tracking-wide text-text-2 outline-none hover:bg-raised hover:text-(--k) focus-visible:bg-raised focus-visible:text-(--k)"
                onClick={() => {
                  close();
                  onPick(s);
                }}
              >
                {s.label}
              </button>
            ))
          }
        </Dropdown>
      )}
    </div>
  );
}
