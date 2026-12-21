import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';

interface TriggerProps {
  ref: RefObject<HTMLButtonElement | null>;
  open: boolean;
  toggle: () => void;
  'aria-expanded': boolean;
  'aria-haspopup': 'menu' | 'dialog';
}

/**
 * Düğmeye bağlı açılır panel. Panel `body`'ye taşınır ve pencereye göre konumlanır: kaydırılan
 * listenin altında kesilmez, sığmazsa düğmenin üstünde açılır. Düğme yer değiştirirse (kaydırma,
 * üstteki satırların büyümesi) panel onu izler; düğme görünümden çıkarsa, dışarı tıklayınca ya da
 * Esc'ye basınca kapanır. (Önceden her kaydırmada kapanıyordu: süren işlerin satırları büyüyüp
 * tarayıcı kaydırmayı ayarladığında açık menü kendiliğinden kapanıyordu.)
 */
export function Dropdown({
  trigger,
  children,
  label,
  kind = 'menu',
  align = 'end',
  className = '',
}: {
  trigger: (p: TriggerProps) => ReactNode;
  children: (close: () => void) => ReactNode;
  /** Ekran okuyucu için panel adı. */
  label: string;
  kind?: 'menu' | 'dialog';
  align?: 'start' | 'end';
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ top: number; left?: number; right?: number } | null>(null);
  const anchor = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);

  const close = useCallback((refocus = true) => {
    setOpen(false);
    setPos(null);
    if (refocus) anchor.current?.focus();
  }, []);

  /** Paneli düğmeye göre yerleştirir; konum değişmediyse yeniden çizdirmez. */
  const place = useCallback(() => {
    if (!anchor.current) return;
    const r = anchor.current.getBoundingClientRect();
    const h = panel.current?.offsetHeight ?? 0;
    const below = r.bottom + 6;
    const top = below + h > window.innerHeight - 8 && r.top - h - 6 > 8 ? r.top - h - 6 : below;
    const next =
      align === 'end' ? { top, right: Math.max(8, window.innerWidth - r.right) } : { top, left: Math.max(8, r.left) };
    setPos((p) => (p && p.top === next.top && p.left === next.left && p.right === next.right ? p : next));
  }, [align]);

  useLayoutEffect(() => {
    if (open) place();
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    const first = panel.current?.querySelector<HTMLElement>('button, input, [tabindex]');
    first?.focus({ preventScroll: true });
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (!panel.current?.contains(t) && !anchor.current?.contains(t)) close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        close();
      }
    };
    // Düğmeyi her karede izle: görünümden çıktıysa kapat, yer değiştirdiyse paneli taşı.
    let frame = requestAnimationFrame(function follow() {
      const a = anchor.current;
      const r = a?.getBoundingClientRect();
      if (!a || !a.isConnected || !r || r.bottom < 0 || r.top > window.innerHeight) {
        close(false);
        return;
      }
      place();
      frame = requestAnimationFrame(follow);
    });
    document.addEventListener('mousedown', onDown);
    document.addEventListener('keydown', onKey, true);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('mousedown', onDown);
      document.removeEventListener('keydown', onKey, true);
    };
  }, [open, close, place]);

  return (
    <>
      {trigger({
        ref: anchor,
        open,
        toggle: () => (open ? close(false) : setOpen(true)),
        'aria-expanded': open,
        'aria-haspopup': kind,
      })}
      {open &&
        createPortal(
          <div
            ref={panel}
            role={kind}
            aria-label={label}
            style={pos ? { top: pos.top, left: pos.left, right: pos.right } : { top: 0, left: 0, visibility: 'hidden' }}
            className={`fixed z-50 rounded-lg border border-line-2 bg-panel p-1.5 text-sm shadow-2xl shadow-black/40 ${className}`}
          >
            {children(() => close())}
          </div>,
          document.body,
        )}
    </>
  );
}

/** Menü satırı. */
export function MenuItem({
  children,
  onClick,
  selected,
  className = '',
}: {
  children: ReactNode;
  onClick: () => void;
  selected?: boolean;
  className?: string;
}) {
  return (
    <button
      type="button"
      role={selected === undefined ? 'menuitem' : 'menuitemradio'}
      aria-checked={selected}
      onClick={onClick}
      className={`flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-text-2 outline-none hover:bg-raised hover:text-text focus-visible:bg-raised focus-visible:text-text ${
        selected ? 'text-text' : ''
      } ${className}`}
    >
      {children}
    </button>
  );
}
