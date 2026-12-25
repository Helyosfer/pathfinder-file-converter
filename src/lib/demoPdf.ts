// PDF sayfa düzenleyicisinin tarayıcı önizlemesindeki belgeleri (`ipc.demo.ts` kullanır; derlenmiş
// uygulamaya girmez). `sifreli` adlı dosya kilitli, `bozuk` adlı dosya bozuk, `imzali` adlı dosya
// imzalıdır; `kitap` 1.000 sayfadır; `degisen` adlı dosya her okunuşta değişmiş çıkar.
import type { JobResult, PageRef, PagesMode, PdfInfo } from './ipc';

const COUNT: Record<string, number> = {
  'rapor.pdf': 12,
  'taranmis-sozlesme.pdf': 24,
  'taranmis-fatura.pdf': 3,
  'imzali-belge.pdf': 5,
  'ek-dosya.pdf': 4,
  'kitap.pdf': 1000,
};

const hash = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
const A4 = [595, 842] as const;

/** Raporun birkaç sayfası yatay. */
const landscape = (name: string, page: number) => name.startsWith('rapor') && (page === 4 || page === 5);

let reads = 0;

/** Hata kodu ya da sayfa listesi. */
export function demoPdfInfo(name: string): PdfInfo | string {
  if (name.includes('sifreli')) return 'encrypted';
  if (name.includes('bozuk')) return 'decode';
  const count = COUNT[name] ?? 1 + (hash(name) % 9);
  const pages = Array.from({ length: count }, (_, thumb) => {
    const [width, height] = landscape(name, thumb) ? [A4[1], A4[0]] : A4;
    return { width, height, thumb };
  });
  const stamp = name.includes('degisen') ? `${name} ${(reads += 1)}` : name;
  return { pages, signed: name.includes('imzali'), stamp };
}

export function demoPdfSave(names: string[], pages: PageRef[], mode: PagesMode, stem: string): JobResult {
  const used = new Set(pages.map((p) => names[p.source]));
  const notes = [...used].some((n) => n.includes('imzali')) ? ['signature'] : [];
  if (mode === 'single' || pages.length === 1) return { files: [`${stem} (1).pdf`], dir: null, notes };
  const digits = Math.max(2, String(pages.length).length);
  const own = stem.split('/').pop();
  const files = pages.map((_, i) => `${stem}/${own}-${String(i + 1).padStart(digits, '0')}.pdf`);
  return { files, dir: stem, notes };
}

/** Belgeye benzeyen bir küçük resim; tuval yoksa (sınama ortamı) `null`. */
export function demoPdfThumb(name: string, page: number, side: number): string | null {
  const [w, h] = landscape(name, page) ? [A4[1], A4[0]] : A4;
  const canvas = document.createElement('canvas');
  const scale = side / Math.max(w, h);
  canvas.width = Math.round(w * scale);
  canvas.height = Math.round(h * scale);
  const c = canvas.getContext('2d');
  if (!c) return null;
  const scanned = name.includes('taranmis');
  let seed = 1 + (hash(`${name}/${page}/`) % 2147483646);
  const rnd = () => ((seed = (seed * 48271) % 2147483647) % 1000) / 1000;
  c.scale(scale, scale);
  c.fillStyle = scanned ? '#f3efe4' : '#ffffff';
  c.fillRect(0, 0, w, h);
  if (scanned) {
    c.translate(w / 2, h / 2);
    c.rotate((rnd() - 0.5) * 0.04);
    c.translate(-w / 2, -h / 2);
  }
  const ink = scanned ? '#5c574e' : '#4a4754';
  const tint = `hsl(${hash(name) % 360} 55% 48%)`;
  const bar = (x: number, y: number, width: number, height: number, color: string) => {
    c.fillStyle = color;
    c.fillRect(x, y, width, height);
  };
  let y = 70;
  if (page === 0) {
    bar(60, 60, w - 120, 12, tint);
    bar(60, 110, (w - 120) * 0.7, 34, ink);
    y = 190;
  } else if (rnd() < 0.45) {
    bar(60, y, (w - 120) * (0.3 + rnd() * 0.3), 20, ink);
    y += 50;
  }
  while (y < h - 110) {
    if (rnd() < 0.12 && y < h - 320) {
      const height = 150 + rnd() * 70;
      bar(60, y, w - 120, height, scanned ? '#ddd6c6' : '#ece9f1');
      for (let i = 0; i < 6; i += 1) {
        const top = height * (0.25 + rnd() * 0.6);
        bar(90 + (i * (w - 180)) / 6, y + height - top, (w - 180) / 9, top - 12, tint);
      }
      y += height + 30;
      continue;
    }
    for (let i = 2 + Math.floor(rnd() * 5); i > 0 && y < h - 110; i -= 1) {
      bar(60, y, (w - 120) * (i === 1 ? 0.3 + rnd() * 0.4 : 0.92 + rnd() * 0.08), 9, `${ink}99`);
      y += 24;
    }
    y += 20;
  }
  c.fillStyle = ink;
  c.font = '26px sans-serif';
  c.textAlign = 'center';
  c.fillText(String(page + 1), w / 2, h - 42);
  return canvas.toDataURL('image/jpeg', 0.8);
}
