import type { Format, Kind, Lang, PerfLevel, Profile, Settings } from '../../lib/ipc';
import { pathParts } from '../../lib/platform';

export const KINDS: Kind[] = ['image', 'video', 'audio', 'subtitle', 'pdf', 'document'];

/** Arka uçtaki varsayılanların aynısı: düşük düzey, henüz yapılandırılmamış. */
export function defaultSettings(): Settings {
  return {
    version: 1,
    language: null,
    outputDir: null,
    perf: { level: 'low', configured: false, jobs: 1, compressSeconds: 5 },
    hwVideo: 'auto',
    advanced: false,
    keepMetadata: false,
    hideCategoryTabs: false,
  look: 'folder',
    thumbnails: false,
    profiles: [],
    activeProfile: null,
  };
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Düzeyin iş sayısı (`c` = mantıksal çekirdek); arka uçtaki formülün aynısı. */
export function jobsFor(level: Exclude<PerfLevel, 'custom'>, cores: number): number {
  const c = Math.max(1, Math.floor(cores));
  if (level === 'low') return 1;
  if (level === 'medium') return clamp(Math.floor(c / 2), 1, 4);
  return clamp(c - 1, 1, 8);
}

export function compressSecondsFor(level: Exclude<PerfLevel, 'custom'>): number {
  return level === 'low' ? 5 : level === 'medium' ? 15 : 30;
}

/** İlk açılışta ya da dil/performans seçilmemişse karşılama gösterilir. */
export const needsFirstRun = (s: Settings) => s.language === null || !s.perf.configured;

export const activeProfile = (s: Settings): Profile | null =>
  s.profiles.find((p) => p.id === s.activeProfile) ?? null;

/** Her dönüşümün kayıt yeri: etkin profilinki, yoksa ayarlardaki, yoksa kaynağın yanı (`null`). */
export function resolveOutDir(s: Settings): string | null {
  return activeProfile(s)?.outputDir ?? s.outputDir ?? null;
}

export function systemLanguage(nav: string | undefined): Lang {
  return nav?.toLowerCase().startsWith('tr') ? 'tr' : 'en';
}

export function newProfile(name: string): Profile {
  const id = `p-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
  return { id, name, targets: {}, maxBytes: null, outputDir: null };
}

/** Profil düzenleyicide tür başına seçilebilen hedefler. */
export const PROFILE_TARGETS: Record<Kind, Format[]> = {
  image: ['jpeg', 'png', 'webp', 'avif', 'pdf', 'gif', 'tiff', 'bmp', 'ico'],
  video: ['mp4', 'webm', 'mkv', 'mov', 'gif', 'mp3'],
  audio: ['mp3', 'wav', 'flac', 'ogg', 'm4a'],
  pdf: ['jpeg', 'png', 'webp'],
  document: ['pdf', 'epub'],
  subtitle: ['srt', 'vtt', 'ass', 'txt'],
};

const LABELS: Partial<Record<Format, string>> = { jpeg: 'JPG' };
export const formatLabel = (f: Format) => LABELS[f] ?? f.toUpperCase();

/** Klasör yolunun kısa hâli: son iki parça. */
export function shortPath(path: string): string {
  const parts = pathParts(path);
  const sep = path.includes('/') ? '/' : '\\';
  return parts.length <= 2 ? path : `…${sep}${parts.slice(-2).join(sep)}`;
}
