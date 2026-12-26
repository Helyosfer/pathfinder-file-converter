import type { Kind } from '../lib/ipc';

/** Rengi ve simgesi olan türler; `gif` kendi sekmesidir, `other` tanınmayan dosyadır. */
export type Hue = Kind | 'all' | 'gif' | 'other';

/** `--k` rengini veren sınıf (index.css). */
export const hue = (k: Hue | null | undefined) => `pf-k-${k ?? 'other'}`;

export const KIND_PATHS: Record<Hue, string> = {
  all: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  image: 'M3 4h18v16H3z M3 17l5-5 4 4 4-6 5 6 M9 9a1 1 0 1 1-2 0 1 1 0 1 1 2 0',
  video: 'M2 5h14v14H2z M16 10l6-4v12l-6-4z',
  audio: 'M9 17V5l12-2v12 M9 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M21 15a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  pdf: 'M5 2h9l5 5v15H5z M14 2v6h5 M8 17l4-6 4 6H8z',
  document: 'M4 2h16v20H4z M8 7h8 M8 12h8 M8 17h5',
  subtitle: 'M3 4h18v16H3z M7 12h4 M14 12h3 M7 16h7 M17 16h.01',
  gif: 'M6 3h15v14H6z M3 7v14h14 M12 7l5 3-5 3z',
  other: 'M5 2h9l5 5v15H5z M14 2v6h5 M12 17v.01 M10 12.5a2 2 0 1 1 2 2',
};

export function KindIcon({ kind, size = 16, className }: { kind: Hue; size?: number; className?: string }) {
  return (
    <svg
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinejoin="round"
      strokeLinecap="round"
      className={className}
    >
      <path d={KIND_PATHS[kind]} />
    </svg>
  );
}
