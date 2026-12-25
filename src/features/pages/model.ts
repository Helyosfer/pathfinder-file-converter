import type { PageRef, PdfInfo } from '../../lib/ipc';

/** Düzenleyicideki bir PDF. `info` da `error` da yoksa okunuyor. */
export interface PdfFile {
  path: string;
  name: string;
  info?: PdfInfo;
  /** `errors.<kod>` */
  error?: string;
  /** Düzenleme kapalıyken değişmiş: sayfaları baştan dizildi. */
  changed?: boolean;
}

/** Çıktının bir sayfası; listedeki yeri çıktıdaki sırasıdır. */
export interface PageItem {
  key: number;
  file: number;
  page: number;
  /** Sayfanın kendi dönüşüne eklenen açı: 0, 90, 180, 270. */
  turn: number;
}

interface Step {
  pages: PageItem[];
  selected: ReadonlySet<number>;
}

export interface Editor extends Step {
  /** İlki, düzenleyicinin açıldığı dosyadır: çıktı onun adını alır. */
  files: PdfFile[];
  /** Klavyenin üzerinde durduğu sayfa. */
  active: number | null;
  /** Shift ile seçimin başladığı sayfa. */
  anchor: number | null;
  past: Step[];
  future: Step[];
  nextKey: number;
}

export type Action =
  | { type: 'add'; files: { path: string; name: string }[] }
  /**
   * `added`: sonradan eklenen dosya; sayfaları seçili gelir ve geri alınabilir. Okunmuş dosya için yine
   * gelirse (kapatılmış düzenleme yeniden açıldı) dosyanın değişip değişmediğine bakılır.
   */
  | { type: 'loaded'; file: number; info: PdfInfo; added: boolean }
  | { type: 'failed'; file: number; error: string }
  | { type: 'pick'; key: number; how: 'only' | 'toggle' | 'range' }
  /** Ok tuşları: listedeki yere gider. `range`: seçim başladığı yerden oraya uzar, `pass`: seçim değişmez. */
  | { type: 'go'; to: number; how: 'only' | 'range' | 'pass' }
  | { type: 'pickFile'; file: number }
  | { type: 'all' }
  | { type: 'none' }
  /** Seçili sayfaları bir arada `to` yerine (0 = en başa) bırakır. */
  | { type: 'drop'; to: number }
  /** Seçili sayfaları aralarındaki sırayı bozmadan kaydırır. */
  | { type: 'nudge'; by: number }
  | { type: 'turn'; by: 90 | -90 }
  | { type: 'remove' }
  | { type: 'undo' }
  | { type: 'redo' };

/** Geri alınabilecek en çok adım. */
const HISTORY = 200;

const NONE: ReadonlySet<number> = new Set();

export function newEditor(files: { path: string; name: string }[]): Editor {
  return { files, pages: [], selected: NONE, active: null, anchor: null, past: [], future: [], nextKey: 1 };
}

const step = (e: Editor): Step => ({ pages: e.pages, selected: e.selected });

/** Sayfa listesini değiştiren, geri alınabilen iş. */
function change(e: Editor, next: Partial<Editor>): Editor {
  return { ...e, past: [...e.past.slice(1 - HISTORY), step(e)], future: [], ...next };
}

function restore(e: Editor, to: Step, past: Step[], future: Step[]): Editor {
  const active = to.pages.some((p) => p.key === e.active) ? e.active : (to.pages.find((p) => to.selected.has(p.key))?.key ?? null);
  return { ...e, ...to, past, future, active, anchor: active };
}

export function reducer(e: Editor, a: Action): Editor {
  const index = (key: number | null) => e.pages.findIndex((p) => p.key === key);
  const chosen = e.pages.filter((p) => e.selected.has(p.key));
  switch (a.type) {
    case 'add':
      return { ...e, files: [...e.files, ...a.files] };

    case 'loaded': {
      const { path, name, info: old } = e.files[a.file];
      const changed = !!old && old.stamp !== a.info.stamp;
      const files = e.files.map((f, i) => (i === a.file ? { path, name, info: a.info, changed } : f));
      if (old && !changed) return { ...e, files };
      const fresh = a.info.pages.map((_, page) => ({ key: e.nextKey + page, file: a.file, page, turn: 0 }));
      const nextKey = e.nextKey + fresh.length;
      if (changed) {
        // Eski sayfa numaraları artık başka sayfaları gösteriyor; önceki adımlar da onları taşır.
        const others = e.pages.filter((p) => p.file !== a.file);
        return { ...newEditor(files), pages: insert(others, a.file, fresh), nextKey };
      }
      if (!a.added) {
        // Açılıştaki dosya: geri alınınca kaybolmasın diye eski adımlara da girer.
        const grow = (s: Step) => ({ ...s, pages: insert(s.pages, a.file, fresh) });
        return { ...e, ...grow(e), files, nextKey, past: e.past.map(grow), future: e.future.map(grow) };
      }
      const first = fresh[0]?.key ?? null;
      const selected = new Set(fresh.map((p) => p.key));
      return change(e, { files, pages: insert(e.pages, a.file, fresh), nextKey, selected, active: first, anchor: first });
    }

    case 'failed':
      return { ...e, files: e.files.map((f, i) => (i === a.file ? { ...f, error: a.error } : f)) };

    case 'pick': {
      if (a.how === 'range' && index(e.anchor) !== -1) {
        return { ...e, active: a.key, selected: between(e.pages, index(e.anchor), index(a.key)) };
      }
      if (a.how === 'toggle') {
        const selected = new Set(e.selected);
        if (!selected.delete(a.key)) selected.add(a.key);
        return { ...e, selected, active: a.key, anchor: a.key };
      }
      return { ...e, selected: new Set([a.key]), active: a.key, anchor: a.key };
    }

    case 'go': {
      const to = e.pages[Math.max(0, Math.min(a.to, e.pages.length - 1))];
      if (!to) return e;
      return a.how === 'pass' ? { ...e, active: to.key } : reducer(e, { type: 'pick', key: to.key, how: a.how });
    }

    case 'pickFile': {
      const own = e.pages.filter((p) => p.file === a.file);
      if (own.length === 0) return e;
      return { ...e, selected: new Set(own.map((p) => p.key)), active: own[0].key, anchor: own[0].key };
    }

    case 'all':
      return { ...e, selected: new Set(e.pages.map((p) => p.key)), active: e.active ?? e.pages[0]?.key ?? null };

    case 'none':
      return e.selected.size === 0 ? e : { ...e, selected: NONE };

    case 'drop': {
      const before = e.pages.slice(0, a.to).filter((p) => !e.selected.has(p.key));
      const after = e.pages.slice(a.to).filter((p) => !e.selected.has(p.key));
      const pages = [...before, ...chosen, ...after];
      return chosen.length === 0 || same(pages, e.pages) ? e : change(e, { pages });
    }

    case 'nudge': {
      const pages = nudge(e.pages, e.selected, a.by);
      return same(pages, e.pages) ? e : change(e, { pages });
    }

    case 'turn':
      if (chosen.length === 0) return e;
      return change(e, {
        pages: e.pages.map((p) => (e.selected.has(p.key) ? { ...p, turn: (p.turn + a.by + 360) % 360 } : p)),
      });

    case 'remove': {
      if (chosen.length === 0) return e;
      const pages = e.pages.filter((p) => !e.selected.has(p.key));
      // İmleç silinen ilk sayfanın yerine gelen sayfada kalır.
      const at = Math.min(index(chosen[0].key), pages.length - 1);
      const active = pages[at]?.key ?? null;
      return change(e, { pages, selected: NONE, active, anchor: active });
    }

    case 'undo': {
      const last = e.past.at(-1);
      return last ? restore(e, last, e.past.slice(0, -1), [step(e), ...e.future]) : e;
    }

    case 'redo': {
      const [next, ...rest] = e.future;
      return next ? restore(e, next, [...e.past, step(e)], rest) : e;
    }
  }
}

/** Dosyalar hangi sırayla okunursa okunsun sayfalar dosya sırasıyla dizilir. */
function insert(pages: PageItem[], file: number, fresh: PageItem[]): PageItem[] {
  const next = pages.findIndex((p) => p.file > file);
  const at = next === -1 ? pages.length : next;
  return [...pages.slice(0, at), ...fresh, ...pages.slice(at)];
}

function between(pages: PageItem[], a: number, b: number): ReadonlySet<number> {
  return new Set(pages.slice(Math.min(a, b), Math.max(a, b) + 1).map((p) => p.key));
}

const same = (a: PageItem[], b: PageItem[]) => a.length === b.length && a.every((p, i) => p === b[i]);

/** Seçili sayfalar tek tek ilerler; kenara dayanan durur, arkasındakiler onu geçmez. */
function nudge(pages: PageItem[], selected: ReadonlySet<number>, by: number): PageItem[] {
  let out = pages;
  for (let n = Math.abs(by); n > 0; n -= 1) {
    const next = [...out];
    const order = by < 0 ? next.keys() : [...next.keys()].reverse();
    for (const i of order) {
      const j = i + Math.sign(by);
      if (!selected.has(next[i].key) || !next[j] || selected.has(next[j].key)) continue;
      [next[i], next[j]] = [next[j], next[i]];
    }
    if (same(next, out)) break;
    out = next;
  }
  return out;
}

/** Her dosyanın listede kalan sayfa sayısı. */
export function pagesLeft(e: Editor): number[] {
  const left = e.files.map(() => 0);
  for (const p of e.pages) left[p.file] += 1;
  return left;
}

/** Dosyalardan biri hâlâ okunuyor mu. */
export const isLoading = (e: Editor) => e.files.some((f) => !f.info && !f.error);

/** İmzası kaydedilince geçersiz kalacak dosyalar. */
export function signedFiles(e: Editor): PdfFile[] {
  const left = pagesLeft(e);
  return e.files.filter((f, i) => f.info?.signed && left[i] > 0);
}

/**
 * Arka uca gidecek liste. İlk dosya, sayfası kalmasa da başta durur (çıktının adı ondan gelir);
 * sayfası kalmayan ötekiler gönderilmez.
 */
export function request(e: Editor, only: 'all' | 'selected'): { sources: string[]; stamps: string[]; pages: PageRef[] } {
  const pages = only === 'all' ? e.pages : e.pages.filter((p) => e.selected.has(p.key));
  const used = [...new Set([0, ...pages.map((p) => p.file)])].sort((a, b) => a - b);
  return {
    sources: used.map((i) => e.files[i].path),
    stamps: used.map((i) => e.files[i].info?.stamp ?? ''),
    pages: pages.map((p) => ({ source: used.indexOf(p.file), page: p.page, rotate: p.turn })),
  };
}
