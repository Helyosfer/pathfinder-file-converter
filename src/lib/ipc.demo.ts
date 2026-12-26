// Tarayıcı önizlemesi (`npm run demo`) için sahte arka uç. Derlenmiş uygulamaya girmez
// (vite.config.ts VITE_DEMO=1 ile derlemeyi durdurur). Bütün durumları gösterir:
// - `bozuk` adlı dosyalar dönüşümde hata verir (videolar yarıda),
// - `dev-` ile başlayan büyük resimler kendi biçimlerinde sınıra sığmaz (`cannotReach`), JPG'de sığar,
// - sınırdan küçük resim `alreadySmall` döner,
// - PDF küçültme gerçek motor gibi: `taranmis` adlı PDF'ler (sayfa resimli) birkaç saniyede sığar
//   (gevşek sınırda kayıpsız, sıkıda sayfa resimleri sıkıştırılır, çok sıkıda çözünürlük düşer,
//   150 dpi'nin altına inmeden sığmazsa `cannotReach`); resimsiz PDF yalnızca kayıpsız küçülür;
//   `imzali` adlı PDF `signed`, `sifreli` adlı PDF `encrypted` döner,
// - video işleri gerçek motor gibi sürer (`demoVideo.ts`): akış kopyası saniyeler, kodlama
//   20–60 sn; GIF'in palet geçişinde ilerleme gelmez; `hdr` adlı video kodlanırken ton eşlenir (daha yavaş), `dv5` adlı video kodlanırken `hdr`,
//   `sadece-ses` adlı video GIF'e çevrilirken `noVideo` hatası verir,
// - adres parametreleri: `?hiz=4` video işlerini dört kat hızlandırır, `?videosuz` video desteği
//   kurulu değilmiş gibi `missingComponent` döner,
// - işler gerçek arka uç gibi ayarlardaki iş sayısı kadar aynı anda çalışır, gerisi sırada bekler,
// - OpenH264 bileşeni bellekte taklit edilir (ağ yok): indirme ~4 sn sürer ve iptal edilebilir;
//   `?h264=hata` indirmeyi `network` ile, `?h264=bozuk` kurulu ama bozuk başlatır; bileşen kurulu
//   ve açık değilken H.264'e kodlama gereken işler (ör. `klip.webm` → MP4) `needsH264` ile biter,
// - `eski` ile başlayan altyazı eski kodlamalıymış gibi kendi biçimini de sunar ("SRT (UTF-8)"),
// - ayarlar localStorage'da tutulur; adres `?sifirla` ile açılırsa silinir (ilk açılış yeniden görünür).
import type {
  Api,
  CompressResult,
  DropEvent,
  FileInfo,
  Format,
  JobResult,
  Kind,
  Openh264Status,
  Settings,
  Suggestion,
  SystemScan,
} from './ipc';
import { demoEbookCover, demoEbookPreview } from './demoEbook';
import { demoVideoOf, progressAt, totalMs, videoPlan, type Step } from './demoVideo';
import { demoPdfInfo, demoPdfSave, demoPdfThumb } from './demoPdf';
import openh264LicenseText from '../../src-tauri/licenses/openh264-BINARY_LICENSE.txt?raw';

export type { DropEvent, FileInfo, Format, JobResult, Kind, Suggestion, SupportLink } from './ipc';
export { OPENH264_NOTICE } from './openh264Notice';

const LABEL: Partial<Record<Format, string>> = { jpeg: 'JPG' };
const label = (f: Format) => LABEL[f] ?? f.toUpperCase();

const TARGETS: Partial<Record<Format, Format[]>> = {
  png: ['jpeg', 'webp', 'pdf', 'ico', 'avif', 'gif', 'tiff', 'bmp'],
  jpeg: ['png', 'pdf', 'webp', 'avif', 'ico', 'gif', 'tiff', 'bmp'],
  webp: ['png', 'jpeg', 'gif', 'pdf', 'avif', 'ico', 'tiff', 'bmp'],
  svg: ['png', 'pdf', 'jpeg', 'webp', 'ico'],
  pdf: ['jpeg', 'png', 'webp'],
  heic: ['jpeg', 'png', 'pdf', 'webp', 'avif', 'tiff', 'gif', 'bmp'],
  avif: ['jpeg', 'png', 'webp', 'pdf', 'gif', 'ico', 'tiff', 'bmp'],
  gif: ['png', 'webp', 'jpeg', 'pdf', 'ico', 'bmp', 'tiff', 'avif'],
  tiff: ['jpeg', 'png', 'pdf', 'webp', 'avif', 'gif', 'bmp', 'ico'],
  jxl: ['jpeg', 'png', 'webp', 'pdf', 'avif', 'gif', 'ico', 'tiff', 'bmp'],
  // Video ve ses satırları `pf-core/src/matrix.rs` ile aynı sırada.
  mp4: ['mp3', 'gif', 'webm', 'mov', 'm4a', 'mkv', 'wav', 'avi', 'flac', 'ogg'],
  mov: ['mp4', 'mp3', 'gif', 'webm', 'm4a', 'mkv', 'wav', 'avi', 'flac', 'ogg'],
  mkv: ['mp4', 'mp3', 'webm', 'mov', 'm4a', 'gif', 'wav', 'avi', 'flac', 'ogg'],
  webm: ['mp4', 'mp3', 'gif', 'mov', 'm4a', 'mkv', 'wav', 'avi', 'flac', 'ogg'],
  avi: ['mp4', 'mp3', 'mkv', 'webm', 'mov', 'gif', 'm4a', 'wav', 'flac', 'ogg'],
  ts: ['mp4', 'mkv', 'mp3', 'mov', 'm4a', 'webm', 'gif', 'wav', 'avi', 'flac', 'ogg'],
  mp3: ['wav', 'ogg', 'm4a', 'flac'],
  wav: ['mp3', 'flac', 'm4a', 'ogg'],
  flac: ['mp3', 'wav', 'm4a', 'ogg'],
  ogg: ['mp3', 'wav', 'm4a', 'flac'],
  m4a: ['mp3', 'wav', 'flac', 'ogg'],
  docx: ['pdf', 'epub'],
  odt: ['pdf', 'epub'],
  ods: ['pdf'],
  xlsx: ['pdf'],
  pptx: ['pdf'],
  srt: ['vtt', 'txt', 'ass'],
  vtt: ['srt', 'txt', 'ass'],
  ass: ['srt', 'txt', 'vtt'],
  txt: ['srt', 'vtt', 'ass'],
};

const EXT: Record<string, Format> = {
  ott: 'odt', fodt: 'odt', ods: 'ods', ots: 'ods', fods: 'ods',
  png: 'png', jpg: 'jpeg', jpeg: 'jpeg', webp: 'webp', svg: 'svg', pdf: 'pdf', heic: 'heic', gif: 'gif',
  avif: 'avif', jxl: 'jxl', tif: 'tiff', tiff: 'tiff', mp4: 'mp4', mov: 'mov', mkv: 'mkv', webm: 'webm', avi: 'avi', ts: 'ts', mts: 'ts', m2ts: 'ts', mp3: 'mp3',
  wav: 'wav', flac: 'flac', ogg: 'ogg', opus: 'ogg', m4a: 'm4a', aac: 'm4a', docx: 'docx', odt: 'odt', xlsx: 'xlsx', pptx: 'pptx', ppsx: 'pptx', epub: 'epub',
  srt: 'srt', vtt: 'vtt', ass: 'ass', ssa: 'ass', txt: 'txt',
};

const KIND: Partial<Record<Format, Kind>> = {
  ods: 'document',
  pdf: 'pdf', mp4: 'video', mov: 'video', mkv: 'video', webm: 'video', avi: 'video', ts: 'video', mp3: 'audio',
  wav: 'audio', flac: 'audio', ogg: 'audio', m4a: 'audio', docx: 'document', odt: 'document', xlsx: 'document', pptx: 'document', epub: 'document',
  srt: 'subtitle', vtt: 'subtitle', ass: 'subtitle', txt: 'subtitle',
};

/** Önizleme dosyalarının boyutları; listede olmayanlar addan türetilir. */
const SIZE: Record<string, number> = {
  'tatil.heic': 2_850_000,
  'ekran-goruntusu.png': 3_240_000,
  'ekran-goruntusu-2.png': 2_110_000,
  'ekran-goruntusu-3.png': 4_780_000,
  'dev-poster.png': 48_600_000,
  'kedi.gif': 9_800_000,
  'faks.tif': 1_700_000,
  'kucuk-ikon.png': 38_400,
  'urun.jxl': 43_100,
  'logo.svg': 12_800,
  'aslinda-png.jpg': 640_000,
  'bozuk.webp': 92_000,
  'tatil-videosu.mp4': 184_000_000,
  'ekran-kaydi.mkv': 62_400_000,
  'klip.webm': 18_900_000,
  'eski-kamera.mov': 412_000_000,
  'hdr-telefon.mov': 96_000_000,
  'dolby-dv5.mov': 71_000_000,
  'sadece-ses.mp4': 4_300_000,
  'konser.flac': 41_200_000,
  'sesli-mesaj.opus': 96_000,
  'rapor.pdf': 1_320_000,
  'taranmis-sozlesme.pdf': 24_600_000,
  'taranmis-fatura.pdf': 6_850_000,
  'imzali-belge.pdf': 3_400_000,
  'gezi-notlari.odt': 38_000,
  'film.srt': 96_400,
  'dizi-altyazi.ass': 214_000,
  'butce.ods': 61_000,
  'notlar.docx': 54_000,
  'sunum.pptx': 7_300_000,
  'yedek.xyz': 7_000,
};

const fileName = (path: string) => path.split('/').pop() ?? path;
const sizeOf = (path: string) => SIZE[fileName(path)] ?? 180_000 + fileName(path).length * 91_337;

function info(path: string): FileInfo {
  const name = fileName(path);
  const ext = name.includes('.') ? name.split('.').pop()!.toLowerCase() : '';
  const format = EXT[ext] ?? null;
  const own = format && KIND[format] === 'subtitle' && name.startsWith('eski') ? [format] : [];
  const targets: Suggestion[] = [...own, ...((format && TARGETS[format]) || [])].map((f, i) => ({
    format: f,
    label: own.includes(f) ? `${label(f)} (UTF-8)` : label(f),
    top: i < 3,
  }));
  return {
    path,
    name,
    size: sizeOf(path),
    format,
    label: format ? label(format) : null,
    kind: format ? (KIND[format] ?? 'image') : null,
    extMismatch: name.startsWith('aslinda'),
    targets,
    error: !format ? 'unknown' : targets.length === 0 ? 'notYet' : null,
  };
}

const running = new Map<string, () => void>();

// --- İş sınırı: gerçek arka uçtaki semafor gibi sıra (ilk gelen ilk çalışır) ---

const waiting: { id: string; go: () => void; stop: () => void }[] = [];
let active = 0;

function pump() {
  const limit = validate(load()).perf.jobs;
  while (active < limit && waiting.length > 0) {
    active += 1;
    waiting.shift()!.go();
  }
}

/** İş sırası gelince çözülür; sıradayken iptal edilirse `cancelled` ile reddedilir. */
function acquire(id: string) {
  return new Promise<void>((resolve, reject) => {
    const entry = {
      id,
      go: () => resolve(),
      stop: () => {
        const at = waiting.indexOf(entry);
        if (at !== -1) waiting.splice(at, 1);
        running.delete(id);
        reject('cancelled');
      },
    };
    waiting.push(entry);
    running.set(id, entry.stop);
    pump();
  });
}

function release() {
  active -= 1;
  pump();
}

/**
 * Sahte iş: sırasını bekler, `steps` boyunca `onProgress` gönderir (Tauri katmanı gibi yalnızca
 * %1'lik değişimleri), sonunda `finish` sonucunu döner ya da hata koduyla reddeder. Sessiz
 * adımlarda olay gelmez. `tick`: olay aralığı (ffmpeg `-progress` 500 ms'de bir yazar).
 */
async function timeline<T>(
  id: string,
  onProgress: (p: number) => void,
  steps: Step[],
  finish: () => T | { error: string },
  tick = 500,
) {
  await acquire(id);
  // Gerçek arka uç gibi: iş sınırından geçen iş hemen 0 ilerlemesi alır (çalıştığı kesin bilinsin).
  onProgress(0);
  const plan = { steps };
  const total = totalMs(plan);
  return new Promise<T>((resolve, reject) => {
    const t0 = Date.now();
    let last = 0;
    const end = () => {
      clearInterval(timer);
      running.delete(id);
      release();
    };
    const step = () => {
      const t = Date.now() - t0;
      if (t >= total) {
        end();
        const r = finish();
        if (r && typeof r === 'object' && 'error' in r) return reject(r.error);
        if (last < 1) onProgress(1);
        return resolve(r as T);
      }
      const p = progressAt(plan, t);
      if (p !== null && (p >= 1 || p - last >= 0.01)) {
        last = p;
        onProgress(p);
      }
    };
    // Olay aralığı biraz oynar (ffmpeg'in blokları tam düzenli gelmez).
    const timer = setInterval(step, tick + Math.round((Math.random() - 0.5) * tick * 0.2));
    running.set(id, () => {
      end();
      reject('cancelled');
    });
  });
}

/** Resim/ses işi: kısa, düzgün ilerleyen tek adım. */
const quick = (speed: number): Step[] => [{ ms: Math.round((1200 + Math.random() * 1400) / speed), from: 0, to: 1 }];

/**
 * PDF küçültme taklidi (`compress/pdf.rs`): önce kayıpsız yeniden paketleme (~%8), sonra sayfa
 * resimleri. Taranmış PDF'te 300 dpi'den 150 dpi'ye inmek boyutu ~4'te birine indirir; daha
 * aşağısı okunabilirlik için reddedilir (`cannotReach`). İş, resim küçültmeden uzun sürer.
 */
function demoPdfCompress(
  id: string,
  path: string,
  maxBytes: number,
  outDir: string | null,
  onProgress: (p: number) => void,
  before: number,
) {
  const name = fileName(path);
  const scanned = name.includes('taranmis');
  const steps: Step[] = [{ ms: Math.round((scanned ? 4200 : 1500) + Math.random() * 1800), from: 0, to: 1 }];
  return timeline<CompressResult>(id, onProgress, steps, () => {
    if (name.includes('bozuk')) return { error: 'decode' };
    if (name.includes('sifreli')) return { error: 'encrypted' };
    if (name.includes('imzali')) return { error: 'signed' };
    if (before <= maxBytes) return { error: 'alreadySmall' };
    const ratio = maxBytes / before;
    const lossless = ratio >= 0.93;
    if (!lossless && (!scanned || ratio < 0.06)) return { error: 'cannotReach' };
    const method = lossless ? 'lossless' : ratio >= 0.22 ? 'lossy' : 'resized';
    const after = lossless
      ? Math.round(before * (0.9 + Math.random() * 0.02))
      : Math.min(before - 1, Math.round(maxBytes * (0.86 + Math.random() * 0.12)));
    return { file: `${stemOf(path, outDir)} (küçük).pdf`, before, after, method };
  }, 250);
}

const params = new URLSearchParams(location.search);
const videoSpeed = Math.max(0.05, Number(params.get('hiz')) || 1);
const videoMissing = params.has('videosuz');

const extOf = (f: Format) => (f === 'jpeg' ? 'jpg' : f);
const stemOf = (path: string, outDir: string | null) => {
  const stem = path.replace(/\.[^./]+$/, '');
  return outDir ? `${outDir}/${fileName(stem)}` : stem;
};

// --- Ayarlar ---

const KEY = 'pf-demo-settings';
if (new URLSearchParams(location.search).has('sifirla')) localStorage.removeItem(KEY);

function defaults(): Settings {
  return {
    version: 1,
    language: null,
    outputDir: null,
    perf: { level: 'low', configured: false, jobs: 1, compressSeconds: 5 },
    hwVideo: 'auto',
    advanced: false,
    keepMetadata: false,
    hideCategoryTabs: false,
  look: 'folder',
    thumbnails: false,
    profiles: [
      {
        id: 'p-web',
        name: 'Web için',
        targets: { image: 'webp', video: 'webm', audio: 'mp3', pdf: 'jpeg' },
        maxBytes: 2_000_000,
        outputDir: null,
      },
      {
        id: 'p-arsiv',
        name: 'Arşiv',
        targets: { image: 'png', audio: 'flac' },
        maxBytes: null,
        outputDir: '/example/files/Arşiv',
      },
    ],
    activeProfile: null,
  };
}

function load(): Settings {
  try {
    const raw = localStorage.getItem(KEY);
    return raw ? { ...defaults(), ...(JSON.parse(raw) as Settings) } : defaults();
  } catch {
    return defaults();
  }
}

const cores = () => Math.max(1, navigator.hardwareConcurrency || 4);
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Arka ucun yaptığı gibi: iş sayısı düzeye göre düzeltilir. */
function validate(s: Settings): Settings {
  const c = cores();
  const { level } = s.perf;
  const jobs =
    level === 'low' ? 1 : level === 'medium' ? clamp(Math.floor(c / 2), 1, 4) : level === 'high' ? clamp(c - 1, 1, 8) : clamp(s.perf.jobs, 1, c);
  const compressSeconds =
    level === 'low' ? 5 : level === 'medium' ? 15 : level === 'high' ? 30 : clamp(s.perf.compressSeconds, 1, 300);
  const hwVideo = s.hwVideo === 'on' || s.hwVideo === 'off' ? s.hwVideo : 'auto';
  return { ...s, hwVideo, perf: { ...s.perf, jobs, compressSeconds } };
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

// --- OpenH264 bileşeni (taklit; ağ yok) ---

const h264Mode = new URLSearchParams(location.search).get('h264');
const h264: Openh264Status = {
  state: h264Mode === 'bozuk' ? 'broken' : 'notInstalled',
  enabled: false,
  version: null,
  availableVersion: '2.7.0',
  lastError: null,
};
let h264Cancel: (() => void) | null = null;
const h264Snapshot = () => ({ ...h264 });

async function demoH264Download(onProgress: (p: number) => void): Promise<Openh264Status> {
  if (h264.state === 'downloading') throw 'busy';
  const before = h264.state;
  h264.state = 'downloading';
  let cancelled = false;
  h264Cancel = () => (cancelled = true);
  try {
    for (let i = 0; i <= 40; i++) {
      if (cancelled) {
        h264.state = before;
        h264.lastError = 'cancelled';
        throw 'cancelled';
      }
      onProgress(i / 40);
      if (h264Mode === 'hata' && i === 12) {
        h264.state = before;
        h264.lastError = 'network';
        throw 'network';
      }
      await wait(100);
    }
    Object.assign(h264, { state: 'installed', enabled: true, version: '2.7.0', lastError: null });
    return h264Snapshot();
  } finally {
    h264Cancel = null;
  }
}

export const api: Api = {
  inspect: async (paths) => paths.map(info),

  convert(id, path, target, outDir, onProgress) {
    const finish = () => {
      if (path.includes('bozuk')) return { error: 'decode' };
      const stem = stemOf(path, outDir);
      if ((path.endsWith('.pdf') && path.includes('rapor')) || (path.endsWith('.tif') && target !== 'pdf')) {
        const name = fileName(stem);
        return { files: [1, 2, 3].map((n) => `${stem}/${name}-0${n}.${extOf(target)}`), dir: stem };
      }
      // Belgelerde kendi motorun atladıkları gösterilir.
      const own = EXT[path.split('.').pop()!.toLowerCase()];
      const notes =
        own === 'docx' ? ['chart', 'comments'] : own === 'pptx' ? ['speakerNotes'] : own === 'gif' && target !== 'webp' ? ['animation'] : [];
      return { files: [`${stem}.${extOf(target)}`], dir: null, notes };
    };
    const video = demoVideoOf(fileName(path));
    if (video) {
      const missing = videoMissing || fileName(path).includes('videosuz');
      const noH264 = !(h264.state === 'installed' && h264.enabled);
      const plan = videoPlan(video, target, { speed: videoSpeed, missing, noH264 });
      return timeline<JobResult>(id, onProgress, plan.steps, () => (plan.error ? { error: plan.error } : finish()));
    }
    return timeline<JobResult>(id, onProgress, quick(1), finish, 180);
  },

  compress(id, path, maxBytes, to, outDir, onProgress) {
    const before = sizeOf(path);
    const own = EXT[path.split('.').pop()!.toLowerCase()];
    if (own === 'pdf') return demoPdfCompress(id, path, maxBytes, outDir, onProgress, before);
    return timeline<CompressResult>(id, onProgress, quick(0.7), () => {
      if (path.includes('bozuk')) return { error: 'decode' };
      if (own === 'tiff') return { error: 'manyPages' };
      if (!to && before <= maxBytes) return { error: 'alreadySmall' };
      if (fileName(path).startsWith('dev-') && to !== 'jpeg' && maxBytes < before / 8) return { error: 'cannotReach' };
      const ratio = Math.min(1, maxBytes / before);
      const least = own === 'gif' ? 'framesResized' : 'resized';
      const method = ratio > 0.85 ? 'lossless' : ratio > 0.2 ? 'lossy' : least;
      const after =
        before <= maxBytes
          ? Math.round(before * (0.7 + Math.random() * 0.2))
          : Math.min(before - 1, Math.round(maxBytes * (0.86 + Math.random() * 0.12)));
      const ext = extOf(to ?? own ?? 'png');
      return { file: `${stemOf(path, outDir)} (küçük).${ext}`, before, after, method };
    }, 180);
  },

  ebookPreview: demoEbookPreview,

  ebookCover: demoEbookCover,

  createEbook(id, path, options, outDir, onProgress) {
    console.info('[demo] e-kitap ayarları:', options);
    return timeline<JobResult>(id, onProgress, quick(1), () => {
      if (path.includes('bozuk')) return { error: 'decode' };
      return { files: [`${stemOf(path, outDir)}.epub`], dir: null, notes: [] };
    }, 180);
  },

  cancel: async (id) => running.get(id)?.(),

  async pdfInfo(path) {
    await wait(150);
    const info = demoPdfInfo(fileName(path));
    if (typeof info === 'string') throw info;
    return info;
  },

  async pdfThumbs(id, path, pages, side, onThumb) {
    let stopped = false;
    running.set(id, () => (stopped = true));
    for (const page of pages) {
      await wait(20);
      if (stopped) break;
      onThumb({ page, src: demoPdfThumb(fileName(path), page, side) });
    }
    running.delete(id);
    if (stopped) throw 'cancelled';
  },

  pdfSave(id, sources, _stamps, pages, mode, outDir, onProgress) {
    const changed = pages.some((p) => fileName(sources[p.source]).includes('degisen'));
    const finish = () => changed ? { error: 'changed' } : demoPdfSave(sources.map(fileName), pages, mode, stemOf(sources[0], outDir));
    return timeline<JobResult>(id, onProgress, quick(1), finish, 180);
  },

  async getSettings() {
    await wait(60);
    return load();
  },

  async saveSettings(s) {
    const v = validate(s);
    localStorage.setItem(KEY, JSON.stringify(v));
    return v;
  },

  async thumbnail() { throw new Error("preview unavailable"); },

  async gpuStatus() {
    return new URLSearchParams(location.search).get('gpu') === 'yok'
      ? { available: false }
      : { available: true, name: 'NVIDIA Demo GPU', api: 'nvenc' as const };
  },

  async scanSystem(): Promise<SystemScan> {
    await wait(1200);
    const c = cores();
    const memoryMb = 16_384;
    const benchMs = 640;
    const recommended = memoryMb < 6144 || c <= 2 ? 'low' : c >= 8 && memoryMb >= 16_384 ? 'high' : 'medium';
    return { cores: c, memoryMb, benchMs, recommended };
  },

  pickFiles: async () => [
    '/example/files/Resimler/tatil.heic',
    '/example/files/Resimler/ekran-goruntusu.png',
    '/example/files/Resimler/ekran-goruntusu-2.png',
    '/example/files/Resimler/ekran-goruntusu-3.png',
    '/example/files/Resimler/dev-poster.png',
    '/example/files/Resimler/kucuk-ikon.png',
    '/example/files/İndirilenler/urun.jxl',
    '/example/files/Resimler/logo.svg',
    '/example/files/Resimler/aslinda-png.jpg',
    '/example/files/Resimler/bozuk.webp',
    '/example/files/Videolar/tatil-videosu.mp4',
    '/example/files/Videolar/ekran-kaydi.mkv',
    '/example/files/Videolar/klip.webm',
    '/example/files/Videolar/eski-kamera.mov',
    '/example/files/Videolar/hdr-telefon.mov',
    '/example/files/Videolar/dolby-dv5.mov',
    '/example/files/Videolar/sadece-ses.mp4',
    '/example/files/Müzik/sesli-mesaj.opus',
    '/example/files/Müzik/konser.flac',
    '/example/files/Belgeler/rapor.pdf',
    '/example/files/Belgeler/taranmis-sozlesme.pdf',
    '/example/files/Belgeler/taranmis-fatura.pdf',
    '/example/files/Belgeler/imzali-belge.pdf',
    '/example/files/Belgeler/gezi-notlari.odt',
    '/example/files/Belgeler/butce.ods',
    '/example/files/Belgeler/notlar.docx',
    '/example/files/Belgeler/kapakli-hikaye.docx',
    '/example/files/Belgeler/sunum.pptx',
    '/example/files/Belgeler/yedek.xyz',
  ],

  pickPicture: async () => '/example/files/Resimler/kapak.jpg',

  pickFolder: async () => '/example/files/Masaüstü/Dönüştürülenler',

  pickPdfs: async () => ['/example/files/Belgeler/ek-dosya.pdf'],

  reveal: async (path) => console.info('[demo] klasörde göster:', path),

  appVersion: async () => '0.2.1',

  openh264Status: async () => h264Snapshot(),

  openh264Download: demoH264Download,

  openh264Cancel: async () => h264Cancel?.(),

  async openh264SetEnabled(enabled) {
    if (enabled && h264.state !== 'installed') throw 'notInstalled';
    h264.enabled = enabled;
    return h264Snapshot();
  },

  async openh264Remove() {
    if (h264.state === 'downloading') throw 'busy';
    Object.assign(h264, { state: 'notInstalled', enabled: false, version: null });
    return h264Snapshot();
  },

  openh264License: async () => openh264LicenseText,

  openSupportLink: async (kind) => console.info('[demo] destek bağlantısı:', kind),

  async onDrop(handler: (e: DropEvent) => void) {
    const over = (e: DragEvent) => {
      e.preventDefault();
      handler({ type: 'over' });
    };
    const leave = () => handler({ type: 'leave' });
    const drop = (e: DragEvent) => {
      e.preventDefault();
      const names = Array.from(e.dataTransfer?.files ?? []).map((f) => `/example/files/${f.name}`);
      handler({ type: 'drop', paths: names });
    };
    window.addEventListener('dragover', over);
    window.addEventListener('dragleave', leave);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragover', over);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('drop', drop);
    };
  },
};
