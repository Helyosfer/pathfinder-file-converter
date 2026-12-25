import { useEffect, useReducer, useState } from 'react';
import { api } from '../../lib/ipc';

/** Bir istekte çizilecek en çok sayfa: kaydırınca bekleyen istek kısa sürede yer açar. */
const BATCH = 24;
/** Bellekte tutulan küçük resim. */
const KEEP = 800;

export interface Want {
  path: string;
  /** `PageInfo.thumb` */
  thumb: number;
}

const keyOf = (w: Want) => `${w.thumb}\n${w.path}`;

let seq = 0;

/**
 * Küçük resimleri yalnızca görünen sayfalar için, topluca ister. Görünenler değişince artık gerekmeyen
 * istek iptal edilir; gelenler sınırlı sayıda saklanır.
 */
export class ThumbLoader {
  /** `null`: çizilemedi. */
  private got = new Map<string, string | null>();
  private wanted: Want[] = [];
  private job: { id: string; left: Set<string> } | null = null;
  private stopped = false;

  constructor(
    private side: number,
    private changed: () => void,
  ) {}

  get = (w: Want) => this.got.get(keyOf(w));

  /** Görünen sayfalar, ekrandaki sırayla. */
  want(list: Want[]) {
    this.wanted = list;
    if (this.job) {
      const now = new Set(list.map(keyOf));
      if ([...this.job.left].some((k) => now.has(k))) return;
      void api.cancel(this.job.id);
      this.job = null;
    }
    this.next();
  }

  stop() {
    this.stopped = true;
    if (this.job) void api.cancel(this.job.id);
    this.job = null;
  }

  private next() {
    if (this.stopped || this.job) return;
    const missing = this.wanted.filter((w) => !this.got.has(keyOf(w)));
    if (missing.length === 0) return;
    // Her istek tek dosyayı açar.
    const { path } = missing[0];
    const batch = missing.filter((w) => w.path === path).slice(0, BATCH);
    const job = { id: `thumbs-${(seq++).toString(36)}`, left: new Set(batch.map(keyOf)) };
    this.job = job;
    const take = (thumb: number, src: string | null) => {
      const key = keyOf({ path, thumb });
      job.left.delete(key);
      if (this.stopped) return;
      this.keep(key, src);
      this.changed();
    };
    const done = () => {
      if (this.job !== job) return;
      this.job = null;
      // İşçi yarıda kaldıysa gelmeyen sayfalar yeniden istenmez: aynı sayfada yine takılırdı.
      for (const w of batch) if (job.left.has(keyOf(w))) take(w.thumb, null);
      this.next();
    };
    api
      .pdfThumbs(job.id, path, batch.map((w) => w.thumb), this.side, (t) => take(t.page, t.src))
      .then(done, done);
  }

  private keep(key: string, src: string | null) {
    this.got.set(key, src);
    if (this.got.size <= KEEP) return;
    const now = new Set(this.wanted.map(keyOf));
    for (const old of this.got.keys()) {
      if (this.got.size <= KEEP) break;
      if (!now.has(old)) this.got.delete(old);
    }
  }
}

/** Bileşen boyunca yaşayan yükleyici; resim geldikçe bileşen yenilenir (karede en çok bir kez). */
export function useThumbs(side: number): ThumbLoader {
  const [, refresh] = useReducer((n: number) => n + 1, 0);
  const [{ loader, dispose }] = useState(() => {
    let frame = 0;
    const loader = new ThumbLoader(side, () => {
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        refresh();
      });
    });
    const dispose = () => {
      cancelAnimationFrame(frame);
      loader.stop();
    };
    return { loader, dispose };
  });
  useEffect(() => dispose, [dispose]);
  return loader;
}
