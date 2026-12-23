import { useEffect, useId, useRef, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea, [tabindex]:not([tabindex="-1"])';

/**
 * Ortada açılan kalıcı pencere (`role="dialog"`, `aria-modal`). Açılınca `data-autofocus` taşıyan
 * öğeye (yoksa ilk düğmeye) odaklanır, Tab pencerede döner, Escape ve dış tıklama `onClose`'u çağırır
 * (yalnızca bu pencereyi kapatır; altındaki Ayarlar açık kalır), kapanınca odak açan öğeye döner.
 * Küçük ekranda içerik kayar.
 */
export function Dialog({
  title,
  onClose,
  children,
  footer,
  wide = false,
  describedBy,
}: {
  title: string;
  /** `undefined`: kapatılamaz (ör. indirme sürerken iptal düğmesi kullanılır). */
  onClose?: () => void;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean;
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
      if (opener?.isConnected) opener.focus({ preventScroll: true });
    };
  }, []);

  const trap = (e: ReactKeyboardEvent) => {
    if (e.key !== 'Tab') return;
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
      className="fixed inset-0 z-50 flex items-center justify-center overflow-y-auto bg-black/60 p-4"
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
          wide ? 'max-w-2xl' : 'max-w-md'
        }`}
      >
        <h2 id={titleId} className="shrink-0 px-6 pt-5 pb-3 text-[15px] font-semibold">
          {title}
        </h2>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-2 text-[13px] leading-relaxed text-text-2">{children}</div>
        {footer && <div className="flex shrink-0 flex-wrap justify-end gap-2 px-6 pt-3 pb-5">{footer}</div>}
      </div>
    </div>
  );
}
