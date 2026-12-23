import { pathParts } from '../../lib/platform';

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];

/** Okunur dosya boyutu: 1 KB = 1000 B (dosya yöneticilerinin çoğu gibi). */
export function formatSize(bytes: number, lang: string): string {
  let v = bytes;
  let u = 0;
  while (v >= 1000 && u < UNITS.length - 1) {
    v /= 1000;
    u += 1;
  }
  const n = new Intl.NumberFormat(lang, { maximumFractionDigits: u === 0 || v >= 100 ? 0 : 1 }).format(v);
  return `${n} ${UNITS[u]}`;
}

export function baseName(path: string): string {
  return pathParts(path).pop() ?? path;
}

/** Küçültme sınırı: 1 MB = 1 000 000 B, `formatSize` ile aynı. */
export const MB = 1_000_000;

/** En küçük ve en büyük kabul edilen elle sınır (MB). */
export const MIN_MB = 0.05;
export const MAX_MB = 10_000;

/**
 * Elle girilen MB değerini bayta çevirir; virgül de ondalık ayırıcı sayılır. Geçersizse `null`.
 */
export function parseMb(text: string): number | null {
  const s = text.trim().replace(',', '.');
  if (!/^\d+(\.\d+)?$|^\.\d+$/.test(s)) return null;
  const v = Number(s);
  if (!Number.isFinite(v) || v < MIN_MB || v > MAX_MB) return null;
  return Math.round(v * MB);
}

/** Sınırın okunur hâli ("1,5 MB"). */
export const formatLimit = (bytes: number, lang: string) => formatSize(bytes, lang);
