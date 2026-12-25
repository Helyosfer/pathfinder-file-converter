import {
  memo,
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type Ref,
} from 'react';
import { useTranslation } from 'react-i18next';
import type { PdfPage } from '../../lib/ipc';
import { AlertIcon } from '../../ui/icons';
import { hue, type Hue } from '../../ui/kinds';
import { dropAt, INSET, LABEL, layoutOf, position, ratioOf, rowsIn, scrollFor, visible, type Layout } from './layout';
import type { Action, Editor, PageItem } from './model';
import type { ThumbLoader, Want } from './thumbs';

/** Bu kadar kaymadan basış, tıklama sayılır. */
const DRAG_START = 5;
const EDGE = 40;

/** Dosyaların renkleri; tür renkleri iki temada da okunaklı ayarlıdır. */
const FILE_HUES: Hue[] = ['pdf', 'image', 'document', 'audio', 'gif', 'video'];
export const fileHue = (file: number) => hue(FILE_HUES[file % FILE_HUES.length]);

export interface GridHandle {
  focus: () => void;
  /** Süren sürüklemeyi bırakır; sürüklenen bir şey yoksa `false`. */
  cancelDrag: () => boolean;
}

interface Drag {
  x: number;
  y: number;
  to: number;
  mark: { x: number; y: number };
}

/**
 * Sayfa ızgarası. Yalnızca görünen sayfalar çizilir; binlerce sayfalık belge de akıcı kalır.
 * Sürükleme fare olaylarıyla yapılır: pencereye dosya bırakma açıkken tarayıcının kendi
 * sürükle-bırakı Windows'ta çalışmaz.
 */
export function PageGrid({
  editor,
  dispatch,
  many,
  loader,
  ref,
}: {
  editor: Editor;
  dispatch: (a: Action) => void;
  /** Birden çok dosya: sayfaların altında dosya adı ve rengi. */
  many: boolean;
  loader: ThumbLoader;
  ref: Ref<GridHandle>;
}) {
  const { t } = useTranslation();
  const { pages, selected, files, active } = editor;
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [top, setTop] = useState(0);
  const ratio = useMemo(() => ratioOf(pages.map((p) => shownSize(files[p.file].info!.pages[p.page], p.turn))), [pages, files]);
  const l = useMemo(() => layoutOf(size.width, size.height, pages.length, ratio), [size, pages.length, ratio]);
  const [from, to] = visible(l, pages.length, top, size.height);

  useLayoutEffect(() => {
    const el = box.current!;
    // Ölçü yoksa (sınama ortamı) olağan bir pencere varsayılır.
    const read = () => setSize({ width: el.clientWidth || 800, height: el.clientHeight || 600 });
    read();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Görünen sayfaların küçük resimleri.
  useEffect(() => {
    const list: Want[] = [];
    for (const p of pages.slice(from, to)) {
      const thumb = files[p.file].info?.pages[p.page].thumb;
      if (thumb !== null && thumb !== undefined) list.push({ path: files[p.file].path, thumb });
    }
    loader.want(list);
  }, [pages, files, from, to, loader]);

  // İmleç yer değiştirince görünür kalır.
  const at = pages.findIndex((p) => p.key === active);
  useEffect(() => {
    const el = box.current;
    if (at !== -1 && el && size.height) el.scrollTop = scrollFor(l, at, el.scrollTop, size.height);
  }, [active, at, l, size.height]);

  // --- Sürükleme ---

  const press = useRef<{ key: number; x: number; y: number; id: number } | null>(null);
  const [held, setDrag] = useState<Drag | null>(null);
  /** Sürüklerken silinen sayfaların izi kalmaz. */
  const drag = selected.size > 0 ? held : null;
  const live = useRef<Drag | null>(null);
  /** Sürüklemeden sonra tarayıcının gönderdiği tıklama yok sayılır. */
  const ignoreClick = useRef(false);

  const follow = (x: number, y: number) => {
    const el = box.current!;
    const r = el.getBoundingClientRect();
    const { to, ...mark } = dropAt(l, pages.length, x - r.left, y - r.top + el.scrollTop);
    live.current = { x, y, to, mark };
    setDrag(live.current);
  };
  const stop = () => {
    press.current = null;
    live.current = null;
    setDrag(null);
  };

  // Kenara yaklaşınca kendiliğinden kayar.
  const moving = drag !== null;
  useEffect(() => {
    if (!moving) return;
    let frame = requestAnimationFrame(function tick() {
      const el = box.current;
      const d = live.current;
      if (el && d) {
        const r = el.getBoundingClientRect();
        const over = Math.max(0, d.y - (r.bottom - EDGE)) - Math.max(0, r.top + EDGE - d.y);
        if (over !== 0) el.scrollTop += Math.max(-18, Math.min(18, over / 3));
      }
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [moving]);

  useImperativeHandle(ref, () => ({
    focus: () => box.current?.focus({ preventScroll: true }),
    cancelDrag: () => {
      if (!live.current) return false;
      ignoreClick.current = true;
      stop();
      return true;
    },
  }));

  const keyAt = (e: { target: EventTarget }) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-key]');
    return el ? Number(el.dataset.key) : null;
  };

  const onPointerDown = (e: PointerEvent) => {
    ignoreClick.current = false;
    const key = keyAt(e);
    // Dokunmatikte sürükleme, listeyi kaydırmaktır.
    if (key === null || e.button !== 0 || e.pointerType === 'touch') return;
    press.current = { key, x: e.clientX, y: e.clientY, id: e.pointerId };
  };
  const onPointerMove = (e: PointerEvent) => {
    const p = press.current;
    if (!p) return;
    // Düğme pencerenin dışında bırakılmış.
    if (e.buttons === 0) return stop();
    if (!live.current) {
      if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < DRAG_START) return;
      box.current!.setPointerCapture?.(p.id);
      if (!selected.has(p.key)) dispatch({ type: 'pick', key: p.key, how: 'only' });
    }
    follow(e.clientX, e.clientY);
  };
  const onPointerUp = () => {
    if (live.current) {
      ignoreClick.current = true;
      dispatch({ type: 'drop', to: live.current.to });
    }
    stop();
  };

  const onClick = (e: MouseEvent) => {
    if (ignoreClick.current) {
      ignoreClick.current = false;
      return;
    }
    const key = keyAt(e);
    if (key === null) dispatch({ type: 'none' });
    else dispatch({ type: 'pick', key, how: e.shiftKey ? 'range' : e.ctrlKey || e.metaKey ? 'toggle' : 'only' });
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const page = rowsIn(l, size.height) * l.cols;
    const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -l.cols, ArrowDown: l.cols, PageUp: -page, PageDown: page }[e.key];
    const ctrl = e.ctrlKey || e.metaKey;
    const here = Math.max(0, at);
    if (by !== undefined) {
      if (ctrl) dispatch({ type: 'nudge', by });
      else dispatch({ type: 'go', to: at === -1 ? 0 : here + by, how: e.altKey ? 'pass' : e.shiftKey ? 'range' : 'only' });
    } else if (e.key === 'Home' || e.key === 'End') {
      const end = e.key === 'End' ? pages.length : 0;
      if (ctrl) dispatch({ type: 'drop', to: end });
      else dispatch({ type: 'go', to: end, how: e.altKey ? 'pass' : e.shiftKey ? 'range' : 'only' });
    } else if (e.key === ' ' && active !== null) dispatch({ type: 'pick', key: active, how: 'toggle' });
    else return;
    e.preventDefault();
  };

  const shown = at >= from && at < to;
  return (
    <>
      <p id="pages-keys" className="sr-only">
        {t('pages.keys')}
      </p>
      <div
        ref={box}
        role="listbox"
        tabIndex={0}
        data-autofocus
        aria-label={t('pages.grid')}
        aria-describedby="pages-keys"
        aria-multiselectable="true"
        aria-activedescendant={shown ? `page-${active}` : undefined}
        // Klavyenin durduğu sayfa belli olana kadar odak halkası ızgaranın kendisindedir.
        className={`group/grid relative min-h-0 flex-1 overflow-y-auto overscroll-contain outline-none ${at === -1 ? 'focus-visible:ring-2 focus-visible:ring-accent/70 focus-visible:ring-inset' : ''}`}
        onScroll={(e) => {
          setTop(e.currentTarget.scrollTop);
          // Sürüklerken (tekerlekle, kenarda) kayan listede imlecin altı değişir.
          if (live.current) follow(live.current.x, live.current.y);
        }}
        onKeyDown={onKeyDown}
        onClick={onClick}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={stop}
      >
        <div className="relative" style={{ height: l.height }}>
          {pages.slice(from, to).map((p, n) => {
            const i = from + n;
            const file = files[p.file];
            const info = file.info!.pages[p.page];
            const { x, y } = position(l, i);
            return (
              <PageCell
                key={p.key}
                item={p}
                n={i + 1}
                total={pages.length}
                info={info}
                name={file.name}
                many={many}
                src={info.thumb === null ? null : loader.get({ path: file.path, thumb: info.thumb })}
                on={selected.has(p.key)}
                active={p.key === active}
                faded={moving && selected.has(p.key)}
                quiet={moving}
                x={x}
                y={y}
                w={l.w}
                h={l.h}
              />
            );
          })}
          {drag && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute top-0 left-0 z-10 w-[3px] -translate-x-1/2 rounded-full bg-accent shadow-[0_0_8px_var(--color-accent)]"
              style={{ transform: `translate(${drag.mark.x - 1.5}px, ${drag.mark.y}px)`, height: l.h }}
            />
          )}
        </div>
        {drag && (
          <div
            aria-hidden="true"
            className="pointer-events-none fixed top-0 left-0 z-20 rounded-full bg-accent bg-linear-to-r from-grad-1 to-grad-2 px-2.5 py-1 text-xs font-semibold whitespace-nowrap text-on-accent shadow-lg shadow-black/30"
            // Sağ kenarda imlecin soluna geçer.
            style={{
              transform: `translate(${drag.x}px, ${drag.y}px) translate(${drag.x > window.innerWidth - 120 ? 'calc(-100% - 8px)' : '14px'}, 12px)`,
            }}
          >
            {t('pages.count', { count: selected.size })}
          </div>
        )}
      </div>
    </>
  );
}

interface CellProps {
  item: PageItem;
  n: number;
  total: number;
  info: PdfPage;
  name: string;
  many: boolean;
  /** `undefined`: henüz gelmedi, `null`: çizilemedi. */
  src: string | null | undefined;
  on: boolean;
  active: boolean;
  faded: boolean;
  /** Sürüklerken ipucu çıkmaz: bırakılacak yeri örterdi. */
  quiet: boolean;
  x: number;
  y: number;
  w: Layout['w'];
  h: Layout['h'];
}

/** Sayfanın düzenleyicide göründüğü en ve boy: yana dönünce yer değiştirir. */
const shownSize = (p: PdfPage, turn: number): [number, number] => (turn % 180 ? [p.height, p.width] : [p.width, p.height]);

const PageCell = memo(function PageCell(p: CellProps) {
  const { t } = useTranslation();
  const { item, n, info, name } = p;
  const label = t('pages.item', { n, total: p.total, name, page: item.page + 1 });
  const parts = [label, item.turn > 0 && t('pages.turned', { deg: item.turn }), p.src === null && t('pages.noPreview')];
  const [w, h] = shownSize(info, item.turn);
  const room = { w: p.w - 2 * INSET, h: p.h - 2 * INSET - LABEL };
  const scale = Math.min(room.w / w, room.h / h);
  return (
    <div
      id={`page-${item.key}`}
      data-key={item.key}
      role="option"
      aria-selected={p.on}
      aria-posinset={n}
      aria-setsize={p.total}
      aria-label={parts.filter(Boolean).join(', ')}
      title={p.quiet ? undefined : p.src === null ? `${label}\n${t('pages.noPreview')}` : label}
      className={`absolute top-0 left-0 flex cursor-default flex-col items-center justify-between rounded-lg transition-[transform,background-color,opacity] duration-200 ease-out motion-reduce:transition-none ${fileHue(item.file)} ${
        p.on ? 'bg-accent/20 ring-1 ring-accent' : 'hover:bg-raised'
      } ${p.active ? 'group-focus-visible/grid:outline-2 group-focus-visible/grid:outline-offset-1 group-focus-visible/grid:outline-accent-ink' : ''} ${p.faded ? 'opacity-40' : ''}`}
      style={{ width: p.w, height: p.h, padding: INSET, transform: `translate(${p.x}px, ${p.y}px)` }}
    >
      {/* Dönen sayfanın yerleşim kutusu alana sığmayabilir: `flex` taşanı da ortalar, `grid` kaydırırdı. */}
      <div className="flex items-center justify-center" style={{ height: room.h, width: room.w }}>
        <div
          className={`grid shrink-0 place-items-center overflow-hidden rounded-[2px] transition-transform duration-200 motion-reduce:transition-none ${
            p.src ? 'bg-white shadow-[0_1px_4px_var(--drop),0_0_0_1px_var(--color-line)]' : 'bg-raised shadow-[0_0_0_1px_var(--color-line-2)]'
          }`}
          style={{ width: info.width * scale, height: info.height * scale, transform: item.turn ? `rotate(${item.turn}deg)` : undefined }}
        >
          {p.src ? (
            <img src={p.src} alt="" draggable={false} className="size-full" />
          ) : (
            p.src === null && <AlertIcon className="text-text-3" style={{ transform: `rotate(${-item.turn}deg)` }} />
          )}
        </div>
      </div>
      <div className="flex h-4 w-full min-w-0 items-center justify-center gap-1 text-[11px] leading-none">
        {p.many ? (
          <>
            <span className="shrink-0 rounded-[4px] bg-(--k) px-1 py-0.5 font-semibold text-(--on-k) tabular-nums">{n}</span>
            {/* Arapça ad da başından okunur: üç nokta kendi yönünün sonuna gelir. */}
            <span dir="auto" className="min-w-0 truncate py-0.5 text-text-2">
              {name}
            </span>
          </>
        ) : (
          <span className={`tabular-nums ${p.on ? 'font-semibold text-text' : 'text-text-2'}`}>{n}</span>
        )}
      </div>
    </div>
  );
});
