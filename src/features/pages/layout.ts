// Sayfa ızgarasının geometrisi. Yerleşim tarayıcıya bırakılmaz: yalnızca görünen sayfalar çizilir ve
// sürüklenen sayfanın bırakılacağı yer imlecin konumundan hesaplanır.

/** Hücrenin kenar payı ve sayfanın altındaki yazının yüksekliği. */
export const INSET = 6;
export const LABEL = 20;
/** Izgaranın kenar boşluğu ve hücreler arası boşluk. */
const PAD = 10;
const GAP = 6;
/** En dar hücre; alçak pencerede daha küçüktür, iki satıra yakını görünsün. */
const WIDE = 112;
const NARROW = 82;
const LOW = 300;
/** Satırların boyunu belirleyen boy/en oranı: dik A4'ten uzun sayfa kendi hücresinde küçülür. */
const TALLEST = 1.415;
const FLATTEST = 0.56;

export interface Layout {
  /** Hücrenin eni ve boyu. */
  w: number;
  h: number;
  cols: number;
  /** İlk sütunun solu. */
  left: number;
  /** Izgaranın bütün yüksekliği. */
  height: number;
}

/** Sayfaların en büyük boy/en oranı: yalnız yatay sayfalı belgede (sunum) satırlar alçalır. */
export function ratioOf(sizes: Iterable<[width: number, height: number]>): number {
  let ratio = 0;
  for (const [w, h] of sizes) ratio = Math.max(ratio, h / w);
  return ratio ? Math.min(TALLEST, Math.max(FLATTEST, ratio)) : TALLEST;
}

/** Sütunlar satırı doldurur. */
export function layoutOf(width: number, height: number, count: number, ratio: number): Layout {
  const min = height < LOW ? NARROW : WIDE;
  const room = Math.max(min, width - 2 * PAD);
  const cols = Math.floor((room + GAP) / (min + GAP));
  const w = Math.floor((room - (cols - 1) * GAP) / cols);
  const h = Math.round((w - 2 * INSET) * ratio) + 2 * INSET + LABEL;
  const rows = Math.ceil(count / cols);
  return {
    w,
    h,
    cols,
    left: Math.max(0, Math.round((width - cols * w - (cols - 1) * GAP) / 2)),
    height: 2 * PAD + Math.max(0, rows * (h + GAP) - GAP),
  };
}

export function position(l: Layout, i: number) {
  return {
    x: l.left + (i % l.cols) * (l.w + GAP),
    y: PAD + Math.floor(i / l.cols) * (l.h + GAP),
  };
}

/** Çizilecek sayfalar `[ilk, son)`: görünen satırlar ve bir satır pay. */
export function visible(l: Layout, count: number, top: number, height: number): [number, number] {
  const row = l.h + GAP;
  const first = Math.max(0, Math.floor((top - PAD) / row) - 1);
  const last = Math.max(0, Math.ceil((top + height - PAD) / row) + 1);
  return [Math.min(count, first * l.cols), Math.min(count, last * l.cols)];
}

/** Pencereye sığan satır sayısı (Page Up / Page Down). */
export const rowsIn = (l: Layout, height: number) => Math.max(1, Math.floor(height / (l.h + GAP)));

/**
 * İmlece en yakın boşluk: sayfaların bırakılacağı sıra (0…count) ve orada gösterilecek işaretin yeri.
 * Satır sonu ile sonraki satırın başı aynı sıradır; işaret imlecin bulunduğu satırda görünür.
 */
export function dropAt(l: Layout, count: number, x: number, y: number) {
  const rows = Math.max(1, Math.ceil(count / l.cols));
  const row = Math.max(0, Math.min(rows - 1, Math.floor((y - PAD + GAP / 2) / (l.h + GAP))));
  const inRow = Math.min(l.cols, count - row * l.cols);
  const col = Math.max(0, Math.min(inRow, Math.round((x - l.left + GAP / 2) / (l.w + GAP))));
  return {
    to: row * l.cols + col,
    x: l.left + col * (l.w + GAP) - GAP / 2,
    y: PAD + row * (l.h + GAP),
  };
}

/** Satırı görünür kılmak için gereken kaydırma; zaten görünüyorsa `top`. */
export function scrollFor(l: Layout, i: number, top: number, height: number): number {
  const { y } = position(l, i);
  if (y - PAD < top) return Math.max(0, y - PAD);
  if (y + l.h + PAD > top + height) return y + l.h + PAD - height;
  return top;
}
