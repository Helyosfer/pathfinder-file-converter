import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { useNow } from '../../ui/useNow';
import { formatClock, isStalled, MIN_SPAN_MS, projected, remaining, roundRemaining, settle, type Anchor } from './eta';

/** Kalan süre metni (`eta.*`). */
export function etaText(t: TFunction, seconds: number): string {
  const r = roundRemaining(seconds);
  if (r.key === 'hours') return t('eta.hours', { hours: r.hours, minutes: r.minutes });
  if (r.key === 'fewSeconds') return t('eta.fewSeconds');
  return t(`eta.${r.key}`, { count: r.count });
}

/**
 * Gösterilecek kalan süre (sn): ham tahmin `settle` çapasına bağlanır, çapa kendi kendine geri sayar.
 * Tahmin yoksa `null`.
 */
export function useSettled(raw: number | null, now: number): number | null {
  const [anchor, setAnchor] = useState<Anchor | null>(null);
  useEffect(() => setAnchor((a) => settle(a, raw, now)), [raw, now]);
  if (raw === null) return null;
  return anchor ? projected(anchor, now) : raw;
}

export type BarMode = 'waiting' | 'indeterminate' | 'determinate';

/** İnce ilerleme çubuğu: belirli (doluluk), belirsiz (kayan parça) ya da boş (sırada). */
export function Bar({
  mode,
  pct,
  busy,
  label,
  valueText,
  className = '',
}: {
  mode: BarMode;
  pct: number;
  /** Belirli çubukta "hâlâ çalışıyor" parıltısı. */
  busy?: boolean;
  label: string;
  valueText?: string;
  className?: string;
}) {
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={mode === 'determinate' ? pct : undefined}
      aria-valuetext={valueText}
      data-mode={mode}
      className={`relative h-1.5 shrink-0 overflow-hidden rounded-full bg-raised ${className}`}
    >
      {mode === 'determinate' && (
        <div
          className="h-full rounded-full bg-accent bg-linear-to-r from-grad-1 via-grad-2 to-grad-3 transition-[width] duration-500 ease-out"
          style={{ width: `${Math.max(pct, 2)}%` }}
        />
      )}
      {mode === 'indeterminate' && <div className="pf-indeterminate absolute inset-y-0 w-2/5 rounded-full" />}
      {mode === 'determinate' && busy && <div className="pf-shimmer absolute inset-0" />}
    </div>
  );
}

interface Props {
  /** Arka uçta çalışıyor (ya da çalıştığı anlaşılıyor); değilse sırada. */
  started: boolean;
  /** İlerleme olayı geldi mi. */
  reported: boolean;
  progress: number;
  samples: { t: number; p: number }[];
  /** Çalışmaya başladığı an (ms). */
  beganAt?: number;
  /** "WEBM biçimine dönüştürülüyor" */
  head: string;
  /** Ekran okuyucu ve ipucu için tam cümle ("… %42"). */
  sentence: string;
  /** Başlamamış işin metni ("Sırada…", "Ekran kartı sırası bekleniyor…"). */
  waitingText: string;
}

/**
 * Süren işin satır içi göstergesi: üstte iş ve yüzde, altta geçen süre ve kalan süre, yanında çubuk.
 * İlk saniyelerde (kısa işlerde hiç) ikinci satır görünmez. İlerleme gelmeyen aşamada (ön okuma, GIF
 * palet geçişi) çubuk belirsiz kayar; olaylar kesilirse çubukta parıltı ve "Hâlâ çalışıyor" görünür.
 */
export function JobProgress({ started, reported, progress, samples, beganAt, head, sentence, waitingText }: Props) {
  const { t } = useTranslation();
  const now = useNow(started);
  const pct = Math.round(progress * 100);
  const stalled = reported && isStalled(samples, now);
  const shown = useSettled(started && reported && !stalled ? remaining(samples, now) : null, now);

  const mode: BarMode = !started ? 'waiting' : reported ? 'determinate' : 'indeterminate';
  const elapsed = started && beganAt !== undefined ? now - beganAt : 0;
  let detail: string | null = null;
  if (started && elapsed >= MIN_SPAN_MS) {
    const what = !reported
      ? t('eta.preparing')
      : stalled
        ? t('eta.working')
        : shown === null
          ? t('eta.estimating')
          : etaText(t, shown);
    detail = `${formatClock(elapsed)} · ${what}`;
  }

  return (
    <>
      <div className="flex w-32 min-w-0 flex-col items-end leading-tight sm:w-48" title={sentence}>
        <span className="flex w-full min-w-0 justify-end gap-1 text-xs text-text-2">
          <span className="truncate">{started ? head : waitingText}</span>
          {started && reported && <span className="shrink-0 tabular-nums text-text">{t('row.pct', { pct })}</span>}
        </span>
        {detail && <span className="max-w-full truncate text-[11px] text-text-3 tabular-nums">{detail}</span>}
      </div>
      <Bar
        mode={mode}
        pct={pct}
        busy={stalled}
        label={sentence}
        valueText={detail ?? undefined}
        className="w-16 sm:w-28"
      />
    </>
  );
}
