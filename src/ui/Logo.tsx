import { useId } from 'react';

/**
 * Pathfinder logosu: köşesinden dönen ok çıkan dosya. `color` asıl logo (gümüş dosya, renk geçişli
 * ok), `mono` tek renkli kardeşi (ok dosyanın içine oyulmuş). Renk geçişi kimlikleri her örnekte
 * ayrıdır; aynı sayfada birden çok logo birbirinin geçişini bozmaz.
 */
export function Logo({ size = 26, variant = 'color', className }: { size?: number; variant?: 'color' | 'mono'; className?: string }) {
  const id = useId().replace(/:/g, '');
  const g = (n: string) => `${n}-${id}`;
  const arrow = variant === 'color' ? `url(#${g('arrow')})` : '#141418';
  const head = variant === 'color' ? '#7B5CFF' : '#141418';
  return (
    <svg viewBox="0 0 100 100" width={size} height={size} className={className} aria-hidden="true">
      <defs>
        <linearGradient id={g('dk')} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#2a2a31" />
          <stop offset="1" stopColor="#0d0d10" />
        </linearGradient>
        <linearGradient id={g('hl')} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fff" stopOpacity=".10" />
          <stop offset=".5" stopColor="#fff" stopOpacity="0" />
        </linearGradient>
        <linearGradient id={g('silver')} x1="0" y1="0" x2="0.6" y2="1">
          <stop offset="0" stopColor="#ffffff" />
          <stop offset="0.6" stopColor="#d9dbe2" />
          <stop offset="1" stopColor="#a9adb8" />
        </linearGradient>
        <linearGradient id={g('fold')} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#8e929e" />
          <stop offset="1" stopColor="#c9ccd5" />
        </linearGradient>
        <linearGradient id={g('arrow')} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#7B5CFF" />
          <stop offset="1" stopColor="#2EE6D6" />
        </linearGradient>
      </defs>
      <rect x=".5" y=".5" width="99" height="99" rx="22" fill={`url(#${g('dk')})`} stroke="#34343c" />
      <rect x="1" y="1" width="98" height="50" rx="21" fill={`url(#${g('hl')})`} />
      <path d="M28 16 H60 L72 28 V84 H28 Z" fill={`url(#${g('silver')})`} />
      <path d="M60 16 V28 H72 Z" fill={`url(#${g('fold')})`} />
      <path d="M60.5 56 A11 11 0 1 1 55.5 46.5" fill="none" stroke={arrow} strokeWidth="6" strokeLinecap="round" />
      <path d="M52 41 L57 46.5 L50.5 49.5" fill="none" stroke={head} strokeWidth="6" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
