import { useTranslation } from 'react-i18next';
import type { SystemScan } from '../../lib/ipc';

/** Tarama sonucu: çekirdek, bellek, ölçüm süresi ve önerilen düzey. */
export function ScanSummary({ scan, className = '' }: { scan: SystemScan; className?: string }) {
  const { t, i18n } = useTranslation();
  const nf = (v: number, d = 0) => new Intl.NumberFormat(i18n.language, { maximumFractionDigits: d }).format(v);
  const cells = [
    { k: t('scan.cores'), v: nf(scan.cores) },
    { k: t('scan.memory'), v: `${nf(scan.memoryMb / 1024, 1)} GB` },
    { k: t('scan.bench'), v: t('scan.seconds', { value: nf(scan.benchMs / 1000, 2) }) },
  ];
  return (
    <div className={className}>
      <dl className="grid grid-cols-3 gap-2">
        {cells.map((c) => (
          <div key={c.k} className="rounded-lg border border-line bg-bg px-3 py-2">
            <dt className="text-[11px] text-text-3">{c.k}</dt>
            <dd className="mt-0.5 text-sm font-semibold tabular-nums">{c.v}</dd>
          </div>
        ))}
      </dl>
      <p className="mt-2.5 text-[13px] text-text-2">
        {t('scan.recommended')}{' '}
        <span className="font-semibold text-accent-ink">{t(`settings.perf.${scan.recommended}`)}</span>
      </p>
    </div>
  );
}
