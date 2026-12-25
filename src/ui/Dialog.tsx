import { useEffect, useId, useRef, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea, [tabindex]:not([tabindex="-1"])';

/**
 * Ortada açılan kalıcı pencere (`role="dialog"`, `aria-modal`). Açılınca `data-autofocus` taşıyan
 * öğeye (yoksa ilk düğmeye) odaklanır, Tab pencerede döner, Escape ve dış tıklama `onClose`'u çağırır
 * (yalnızca bu pencereyi kapatır; altındaki Ayarlar açık kalır), kapanınca odak açan öğeye döner (o öğe
 * artık yoksa bulunduğu yere: klavye kullanan baştan başlamasın).
 * Küçük ekranda içerik kayar. `full`: uygulama penceresinin çoğunu kaplar; başlığın yanına `icon` ve
 * `tools` gelir, içerik kendi boşluğunu ve kaydırmasını ayarlar.
 */
export function Dialog({
  title,
  onClose,
  children,
  footer,
  wide = false,
  full = false,
  icon,
  tools,
  onKeyDown,
  describedBy,
}: {
  title: string;
  /** `undefined`: kapatılamaz (ör. indirme sürerken iptal düğmesi kullanılır). */
  onClose?: () => void;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
  full?: boolean;
  icon?: ReactNode;
  tools?: ReactNode;
  /** Pencerenin kendi kısayolları; odak pencerenin neresindeyse çalışır. */
  onKeyDown?: (e: ReactKeyboardEvent) => void;
  describedBy?: string;
}) {
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  }, [onClose]);

  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const around: HTMLElement[] = [];
    for (let e = opener?.parentElement; e && e !== document.body; e = e.parentElement) around.push(e);
    const root = panel.current!;
    const first = root.querySelector<HTMLElement>('[data-autofocus]') ?? root.querySelector<HTMLElement>('button');
    (first ?? root).focus({ preventScroll: true });
    // Pencere yakalama aşamasında: Ayarlar panelinin Escape dinleyicisine ulaşmadan durdurulur.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      close.current?.();
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      if (opener?.isConnected) return opener.focus({ preventScroll: true });
      const place = around.find((e) => e.isConnected);
      if (!place) return;
      if (place.tabIndex < 0) place.tabIndex = -1;
      place.style.outlineColor = 'var(--color-accent)';
      place.focus({ preventScroll: true });
    };
  }, []);

  const trap = (e: ReactKeyboardEvent) => {
    if (e.key !== 'Tab') return onKeyDown?.(e);
    const items = [...panel.current!.querySelectorAll<HTMLElement>(FOCUSABLE)];
    if (items.length === 0) return e.preventDefault();
    const [head, tail] = [items[0], items[items.length - 1]];
    if (e.shiftKey && document.activeElement === head) {
      e.preventDefault();
      tail.focus();
    } else if (!e.shiftKey && document.activeElement === tail) {
      e.preventDefault();
      head.focus();
    }
  };

  return (
    <div
      className={`fixed inset-0 z-50 flex items-center justify-center overflow-y-auto bg-black/60 ${full ? 'pf-k-pdf p-4 max-sm:p-2 [@media(max-height:480px)]:p-2' : 'p-4'}`}
      onMouseDown={(e) => e.target === e.currentTarget && close.current?.()}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={describedBy}
        tabIndex={-1}
        onKeyDown={trap}
        className={`flex max-h-full w-full flex-col rounded-2xl border border-line-2 bg-panel shadow-2xl shadow-black/50 outline-none ${
          full ? 'h-full max-w-5xl overflow-hidden' : wide ? 'max-w-2xl' : 'max-w-md'
        }`}
      >
        {full ? (
          <div className="flex h-11 shrink-0 items-center gap-2 border-b border-line pr-2 pl-3.5">
            {icon}
            <h2 id={titleId} className="min-w-0 truncate text-sm font-semibold" title={title}>
              {title}
            </h2>
            {tools}
          </div>
        ) : (
          <h2 id={titleId} className="shrink-0 px-6 pt-5 pb-3 text-[15px] font-semibold">
            {title}
          </h2>
        )}
        <div className={full ? 'flex min-h-0 flex-1 flex-col' : 'min-h-0 flex-1 overflow-y-auto px-6 pb-2 text-[13px] leading-relaxed text-text-2'}>
          {children}
        </div>
        {footer && (
          <div className={`flex shrink-0 justify-end gap-2 ${full ? 'items-center border-t border-line px-3 py-2 max-sm:gap-1.5' : 'flex-wrap px-6 pt-3 pb-5'}`}>
            {footer}
          </div>
        )}
      </div>
    </div>
  );
}
