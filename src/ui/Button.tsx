import type { ComponentProps } from 'react';

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'target' | 'icon';

const VARIANTS: Record<ButtonVariant, string> = {
  // Ana eylem: vurgu geçişi (mor → mavi), beyaz yazı.
  primary:
    'h-9 px-4 bg-accent bg-linear-to-r from-grad-1 to-grad-2 text-on-accent font-semibold shadow-sm shadow-grad-2/20 hover:brightness-110',
  secondary: 'h-8 px-3 border border-line-2 bg-raised text-text hover:border-text-3',
  ghost: 'h-8 px-2.5 text-text-2 hover:bg-raised hover:text-text',
  // Hedef biçim düğmesi: tek tıkla dönüşümü başlatır. Kısa adlar aynı genişlikte, uzunu ("SRT (UTF-8)") adı kadar.
  target:
    'pf-target h-7 min-w-13 px-1.5 text-[12px] font-semibold tracking-wide text-text',
  icon: 'size-7 text-text-3 hover:bg-raised hover:text-text',
};

/** Metin düğmesi; metin fiille başlar, cümle düzenindedir. */
export function Button({
  variant = 'secondary',
  className = '',
  type = 'button',
  ...rest
}: ComponentProps<'button'> & { variant?: ButtonVariant }) {
  return (
    <button
      type={type}
      className={`inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-md text-sm whitespace-nowrap transition-[color,background-color,border-color,filter] outline-none focus-visible:ring-2 focus-visible:ring-accent/70 disabled:cursor-default disabled:opacity-45 ${VARIANTS[variant]} ${className}`}
      {...rest}
    />
  );
}
