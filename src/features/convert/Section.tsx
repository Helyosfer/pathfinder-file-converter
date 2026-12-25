import { useMemo } from 'react';
import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import type { Format, Kind, Suggestion } from '../../lib/ipc';
import { CompressMenu } from './CompressMenu';
import { FileRow, type RowActions } from './FileRow';
import { formatClock } from './eta';
import { Bar, etaText, useSettled } from './JobProgress';
import { batchRemaining, batchSummary, canCompress, commonTargets, compressKinds, isBusy, isPending, type BatchSummary, type Item } from './store';
import { useNow } from '../../ui/useNow';
import { Button } from '../../ui/Button';
import { MergeIcon } from '../../ui/icons';
import { hue, KindIcon } from '../../ui/kinds';
import { TargetButtons } from './TargetButtons';

/**
 * Bir türün bölümü: başlıkta toplu şerit ("Hepsini: …", resim ve PDF'lerde "Küçült ▾"), altında satırlar.
 * Toplu şerit en az iki boşta dosya varken görünür.
 */
export function Section({
  kind,
  items,
  highlight,
  onConvertAll,
  onCompressAll,
  onCancelMany,
  onMerge,
  started,
  ...act
}: {
  kind: Kind | null;
  items: Item[];
  /** Etkin profilin bu türdeki hedefi. */
  highlight?: Format | null;
  onConvertAll: (kind: Kind, target: Suggestion) => void;
  onCompressAll: (maxBytes: number, kind: Kind) => void;
  onCancelMany: (paths: string[]) => void;
  /** Bekleyen PDF'leri tek dosyada toplamak için sayfa düzenleyicisini açar. */
  onMerge: (paths: string[]) => void;
  /** Arka uçta çalışan işlerin kimlikleri. */
  started: Set<string>;
} & RowActions) {
  const { t } = useTranslation();
  const bulk = useMemo(() => commonTargets(items), [items]);
  const pending = items.filter(isPending).length;
  const compressible = !!kind && compressKinds.includes(kind) && items.filter(canCompress).length >= 2;
  const title = kind ? t(`kinds.${kind}`) : t('kinds.other');
  const batch = useMemo(() => batchSummary(items), [items]);

  return (
    <section aria-label={title} className={`${hue(kind)} flex flex-col gap-1.5`}>
      <div className="pf-card isolate rounded-2xl">
      <header className="pf-head flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1.5 px-3 py-1.5">
        <h2 className="pf-title flex items-center gap-2 text-sm font-semibold text-text">
          <span className="pf-tile grid size-7 place-items-center rounded-lg">
            <KindIcon kind={kind ?? 'other'} />
          </span>
          {title}
          <span className="font-normal text-text-2 tabular-nums">{items.length}</span>
        </h2>
        {kind && (bulk.length > 0 || compressible) && (
          <div className="pf-bulk ml-auto flex items-center gap-2">
            {bulk.length > 0 && (
              <>
                <span className="text-xs text-text-2 max-sm:hidden">{t('bulk.all', { count: pending })}</span>
                <span className="text-xs text-text-2 sm:hidden">{t('bulk.short')}</span>
                <TargetButtons
                  label={t('bulk.group', { kind: title })}
                  targets={bulk}
                  highlight={highlight}
                  onPick={(s) => onConvertAll(kind, s)}
                />
              </>
            )}
            {compressible && (
              <CompressMenu
                bulk
                note={kind === 'pdf' ? t('compress.pdfNote') : undefined}
                onPick={(bytes) => onCompressAll(bytes, kind)}
              />
            )}
            {kind === 'pdf' && pending >= 2 && (
              <Button
                className="h-7 px-2.5 text-[12px] max-sm:px-2"
                title={t('pages.mergeHint', { count: pending })}
                onClick={() => onMerge(items.filter(isPending).map((it) => it.info.path))}
              >
                <MergeIcon />
                <span className="max-sm:sr-only">{t('pages.merge')}</span>
              </Button>
            )}
          </div>
        )}
      </header>
      <ul className="pf-body">
        {items.map((it) => (
          <FileRow key={it.info.path} item={it} highlight={highlight} started={started.has(it.id)} {...act} />
        ))}
      </ul>
      </div>
      {batch && batch.total >= 2 && (
        <BatchBar
          batch={batch}
          items={items}
          started={started}
          title={title}
          onCancelAll={() => onCancelMany(items.filter((it) => isBusy(it.job)).map((it) => it.info.path))}
        />
      )}
    </section>
  );
}

/**
 * Toplu işin genel ilerlemesi: kaç dosyanın bittiği, geçen ve kalan süre (`batchRemaining`),
 * "Hepsini iptal et".
 */
function BatchBar({
  batch,
  items,
  started,
  title,
  onCancelAll,
}: {
  batch: BatchSummary;
  items: Item[];
  started: Set<string>;
  title: string;
  onCancelAll: () => void;
}) {
  const { t } = useTranslation();
  const now = useNow(true);
  const elapsed = now - batch.startedAt;
  const shown = useSettled(batchRemaining(items, started, now), now);
  const pct = Math.round(batch.fraction * 100);
  const detail = batchDetail(t, batch, elapsed, shown);
  return (
    // Listenin altında ve kaydırırken pencerenin altına yapışık: görünür kalır, belirdiğinde üstteki
    // satırları kaydırmaz (sırayla hedef tıklanırken yanlış satıra basılmasın).
    <div className="sticky bottom-2 z-10 flex items-center gap-3 pf-batch rounded-xl px-3 py-2">
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
        <Bar mode="determinate" pct={pct} label={t('batch.label', { kind: title })} valueText={detail} className="w-full" />
        <span className="truncate text-xs text-text-2 tabular-nums" title={detail}>
          {detail}
        </span>
      </div>
      {batch.busy >= 2 && (
        <Button variant="ghost" className="h-7 px-2 text-xs" onClick={onCancelAll}>
          {t('batch.cancelAll')}
        </Button>
      )}
    </div>
  );
}

function batchDetail(t: TFunction, b: BatchSummary, elapsed: number, shown: number | null) {
  const parts = [t('batch.progress', { finished: b.finished, total: b.total }), formatClock(elapsed)];
  parts.push(shown === null ? t('eta.estimating') : etaText(t, shown));
  return parts.join(' · ');
}
