// Tarayıcı önizlemesi (`ipc.demo.ts`) için sahte e-kitap belgeleri ve kapakları. Dosya adına göre:
// - `hikaye` geçen belge bölümlüdür; `kapakli` geçenin başında resim vardır, `taslak` geçende yalnız
//   kitabın adı başlık yapılmıştır,
// - `bozuk` adlı belge ve resim açılamaz, `kucuk` adlı resim küçüktür,
// - ötekiler başlıksız, tek parça notlardır.
import type { EbookChapters, EbookCover, EbookPreview } from './ipc';

const STORY = [
  'Bölüm 1: Yağmurun Sesi', 'Bölüm 2: Eski Harita', 'Bölüm 3: İğne Deliği', 'Bölüm 4: Kimse Bilmiyordu',
  'Bölüm 5: Gece Treni', 'Bölüm 6: Yarım Kalan Mektup', 'Bölüm 7: Köprünün Altında Bekleyen Adamın Anlattıkları',
  'Bölüm 8: Fırtına', 'Bölüm 9: Dönüş', 'Bölüm 10: Işıklar', 'Bölüm 11: Son Sefer', 'Epilog',
];

const list = (titles: string[], level = 0): EbookChapters => ({
  count: titles.length,
  items: titles.map((title) => ({ title, level })),
});

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Gece mavisi bir kapak çizer; oran resminkidir. */
function paint(width: number, height: number, seed: number): number[] {
  const c = document.createElement('canvas');
  const k = Math.min(320 / width, 512 / height, 1);
  c.width = Math.round(width * k);
  c.height = Math.round(height * k);
  const g = c.getContext('2d')!;
  const sky = g.createLinearGradient(0, 0, 0, c.height);
  sky.addColorStop(0, `hsl(${230 + seed} 45% 16%)`);
  sky.addColorStop(1, `hsl(${265 + seed} 40% 42%)`);
  g.fillStyle = sky;
  g.fillRect(0, 0, c.width, c.height);
  g.fillStyle = '#F4E6BE';
  g.beginPath();
  g.arc(c.width * 0.7, c.height * 0.2, c.width * 0.1, 0, 7);
  g.fill();
  g.fillStyle = `hsl(${240 + seed} 35% 9%)`;
  for (let i = 0; i < 9; i += 1) {
    const h = c.height * (0.18 + ((i * 37 + seed) % 23) / 60);
    g.fillRect((i * c.width) / 9, c.height - h, c.width / 9 - 2, h);
  }
  const raw = atob(c.toDataURL('image/jpeg', 0.8).split(',')[1]);
  return Array.from(raw, (x) => x.charCodeAt(0));
}

export async function demoEbookPreview(path: string): Promise<EbookPreview> {
  await wait(260);
  const name = path.split('/').pop()!.replace(/\.[^.]+$/, '');
  if (name.includes('bozuk')) throw 'decode';
  const ownCover = name.includes('kapakli');
  if (!name.includes('hikaye')) {
    const none = list([]);
    return {
      title: name,
      author: 'Ayşe Öz',
      language: 'tr-TR',
      ownCover,
      cover: null,
      file: `${name}.epub`,
      chapters: { auto: none, topHeading: none, everyHeading: none, pageBreaks: none, single: none },
    };
  }
  const every: EbookChapters = {
    count: STORY.length + 3,
    items: STORY.flatMap((title, i) => [
      { title, level: 0 },
      ...(i % 4 === 2 ? [{ title: `Sahne ${i}`, level: 1 }] : []),
    ]),
  };
  const draft = name.includes('taslak');
  const main = list(draft ? ['Kayıp Şehrin Işıkları'] : STORY);
  return {
    title: ownCover ? 'Kayıp Şehrin Işıkları' : name,
    author: 'Ayşe Öz',
    language: 'tr-TR',
    ownCover,
    cover: ownCover ? paint(1200, 1800, 20) : null,
    file: `${name}.epub`,
    chapters: {
      auto: main,
      topHeading: main,
      everyHeading: every,
      pageBreaks: list(['Kayıp Şehrin Işıkları', 'Bölüm 1: Yağmurun Sesi', 'Şehrin ışıkları birer birer sönerken Çağla pencereye…']),
      single: list([]),
    },
  };
}

export async function demoEbookCover(path: string): Promise<EbookCover> {
  await wait(200);
  if (/bozuk|\.(docx|pdf|xyz)$/.test(path)) throw 'cover';
  const [width, height] = path.includes('kucuk') ? [300, 450] : path.includes('yatay') ? [2400, 1350] : [1600, 2560];
  return { width, height, image: paint(width, height, path.length % 40) };
}
