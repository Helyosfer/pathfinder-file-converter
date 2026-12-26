// Tarayıcı önizlemesi (`npm run demo`) için video işlerinin gerçekçi zaman çizelgesi. Yalnızca
// `ipc.demo.ts` kullanır; derlenmiş uygulamaya girmez. Gerçek motorun
// (`crates/pf-convert/src/video/`) ilerleme biçimini taklit eder:
// - ön okuma (`ffmpeg -i`) sırasında hiç ilerleme olayı yok;
// - `Reporter` 0,05'ten başlar: tek geçişli işler 0,05 → 0,95, sonra yazma ile 1;
// - GIF: palet geçişi boyunca olay yok, sonra 0,3'e sıçrar, 0,3 → 0,95;
// - videodan MP3/WAV/FLAC/OGG: ffmpeg → ara FLAC 0,05 → 0,5, sonra kendi kodlayıcımız 0,5 → 1;
// - akış kopyası saniyeler sürer, kodlama (OpenH264, VP9) kaynağın süresiyle orantılı uzun sürer
//   ve hızı içeriğe göre dalgalanır.
// Tauri katmanının yalnızca %1'lik değişimleri iletmesini `ipc.demo.ts` taklit eder.
import type { Format } from './ipc';

export interface DemoVideo {
  /** Kaynağın süresi (sn). */
  seconds: number;
  video: 'h264' | 'hevc' | 'vp9' | 'none';
  audio: 'aac' | 'opus' | 'pcm' | 'none';
  hdr: boolean;
  /** Dolby Vision profil 5: ton eşlenemez, kodlamada `hdr` hatası (kopya serbest). */
  dolby5: boolean;
  /** Bozuk dosya: iş yarıda `decode` hatasıyla biter. */
  damaged: boolean;
}

export interface Step {
  ms: number;
  from: number;
  to: number;
  /** Bu adımda olay gelmez (ön okuma, GIF palet geçişi). */
  silent?: boolean;
  /** Kodlama: hız içeriğe göre dalgalanır. */
  wobble?: boolean;
}

export interface VideoPlan {
  steps: Step[];
  /** Adımlar bitince işin düşeceği hata kodu. */
  error?: string;
}

export interface PlanOptions {
  /** Hız çarpanı (`?hiz=4` dört kat hızlı). */
  speed?: number;
  /** Video desteği kurulu değil (`?videosuz`). */
  missing?: boolean;
  /**
   * İsteğe bağlı OpenH264 bileşeni kurulu ve açık değil: H.264'e kodlama gereken MP4/MOV/MKV işleri
   * gerçek motor gibi ffmpeg'i hiç çalıştırmadan `needsH264` ile biter.
   */
  noH264?: boolean;
}

const VIDEO_EXT = ['mp4', 'mov', 'mkv', 'webm', 'avi', 'ts', 'mts', 'm2ts'];

/** Önizleme dosyalarının süreleri (sn); listede olmayanlar 45 sn sayılır. */
const SECONDS: Record<string, number> = {
  'tatil-videosu.mp4': 95,
  'ekran-kaydi.mkv': 140,
  'klip.webm': 35,
  'eski-kamera.mov': 70,
  'hdr-telefon.mov': 20,
  'dolby-dv5.mov': 15,
  'sadece-ses.mp4': 180,
};

/**
 * Önizleme video dosyası; video değilse `null`. Adındaki ipuçları: `hdr` (HDR, HEVC; kodlamada ton
 * eşlenir), `dv5` (Dolby Vision profil 5: kodlamada `hdr` hatası),
 * `sadece-ses` (görüntü yok), `bozuk` (yarıda bozulur). WEBM VP9/Opus, MOV H.264/PCM, gerisi H.264/AAC.
 */
export function demoVideoOf(name: string): DemoVideo | null {
  const ext = name.split('.').pop()?.toLowerCase() ?? '';
  if (!VIDEO_EXT.includes(ext)) return null;
  const lower = name.toLowerCase();
  const dolby5 = lower.includes('dv5');
  const hdr = dolby5 || lower.includes('hdr');
  return {
    seconds: SECONDS[lower] ?? 45,
    video: lower.includes('sadece-ses') ? 'none' : hdr ? 'hevc' : ext === 'webm' ? 'vp9' : 'h264',
    audio: ext === 'webm' ? 'opus' : ext === 'mov' && !hdr ? 'pcm' : 'aac',
    hdr,
    dolby5,
    damaged: lower.includes('bozuk'),
  };
}

/** Hedef kapta bu video akışı yeniden kodlanmadan taşınabilir mi. */
function copiesVideo(v: DemoVideo['video'], to: Format): boolean {
  if (v === 'none') return true;
  if (to === 'webm') return v === 'vp9';
  if (to === 'mkv') return true;
  if (to === 'mp4' || to === 'mov') return v === 'h264' || v === 'hevc';
  return false; // AVI: her zaman MPEG-4 Part 2'ye kodlanır.
}

function copiesAudio(a: DemoVideo['audio'], to: Format): boolean {
  if (a === 'none' || to === 'mkv') return true;
  if (to === 'webm') return a === 'opus';
  if (to === 'mp4' || to === 'mov' || to === 'm4a') return a === 'aac';
  return false;
}

/** Kaynağın her saniyesi için kodlama süresi (ms), 1080p için tahmin. */
const ENCODE_MS: Partial<Record<Format, number>> = { mp4: 400, mov: 400, mkv: 400, webm: 600, avi: 220 };
const AUDIO_ENC_MS: Partial<Record<Format, number>> = { mp3: 80, ogg: 100, flac: 30, wav: 10 };


/** HDR kodlamada ton eşleme kare başına ek iş (gerçek motorda 4K'da ~0,19 CPU-sn/kare). */
const tone = (src: DemoVideo) => (src.hdr ? 1.6 : 1);

/** HDR (PQ) kaynakta tepe parlaklık ölçümünün süresi (ms): kodlamadan önce, ilerleme olaysız (≤64 kare). */
const peakScanMs = (src: DemoVideo, sec: number) => (src.hdr ? Math.min(4_000, 600 + 60 * sec) : 0);

/** Bir video işinin zaman çizelgesi. */
export function videoPlan(src: DemoVideo, to: Format, opts: PlanOptions = {}): VideoPlan {
  const k = 1 / (opts.speed && opts.speed > 0 ? opts.speed : 1);
  const step = (ms: number, from: number, upto: number, extra: Partial<Step> = {}): Step => ({
    ms: Math.round(ms * k),
    from,
    to: upto,
    ...extra,
  });
  const probe = step(350, 0, 0, { silent: true });
  const peakScan = (src: DemoVideo, sec: number): Step[] =>
    src.hdr ? [step(peakScanMs(src, sec), 0, 0, { silent: true })] : [];
  const fail = (error: string, steps: Step[] = [probe]): VideoPlan => ({ steps, error });

  if (opts.missing) return fail('missingComponent', [step(60, 0, 0, { silent: true })]);

  const sec = src.seconds;
  const decode = src.video === 'hevc' ? 1.3 : 1;
  let main: Step[];

  if (to === 'gif') {
    if (src.video === 'none') return fail('noVideo');
    if (src.dolby5) return fail('hdr');
    const len = Math.min(sec, 30);
    main = [
      ...peakScan(src, len),
      step(250 * len * decode * tone(src), 0.05, 0.05, { silent: true }),
      step(900 * len * decode * tone(src), 0.3, 0.95, { wobble: true }),
    ];
  } else if (to === 'mp3' || to === 'wav' || to === 'flac' || to === 'ogg') {
    if (src.audio === 'none') return fail('noAudio');
    main = [step(40 * sec, 0.05, 0.5, { wobble: true }), step((AUDIO_ENC_MS[to] ?? 50) * sec, 0.5, 1)];
  } else if (to === 'm4a') {
    if (src.audio === 'none') return fail('noAudio');
    main = copiesAudio(src.audio, to)
      ? [step(800 + 8 * sec, 0.05, 0.95)]
      : [step(50 * sec, 0.05, 0.95, { wobble: true })];
  } else {
    const encode = !copiesVideo(src.video, to);
    if (encode && src.dolby5) return fail('hdr');
    if (encode && opts.noH264 && (to === 'mp4' || to === 'mov' || to === 'mkv')) return fail('needsH264');
    const audioMs = copiesAudio(src.audio, to) ? 0 : 15 * sec;
    main = encode
      ? [
          ...peakScan(src, sec),
          step((ENCODE_MS[to] ?? 400) * sec * decode * tone(src) + audioMs, 0.05, 0.95, { wobble: true }),
        ]
      : [step(900 + 12 * sec + audioMs, 0.05, 0.95)];
  }

  if (src.damaged) {
    // İlk ilerleyen adımın %40'ında bozuk bölüme gelinir.
    const i = main.findIndex((s) => !s.silent);
    const s = main[i];
    const cut = { ...s, ms: Math.round(s.ms * 0.4), to: s.from + (s.to - s.from) * 0.4 };
    return fail('decode', [probe, ...main.slice(0, i), cut]);
  }
  const last = main.at(-1)!;
  const tail = last.to < 1 ? [step(120, last.to, 1)] : [];
  return { steps: [probe, ...main, ...tail] };
}

export const totalMs = (plan: VideoPlan) => plan.steps.reduce((a, s) => a + s.ms, 0);

/** Dalgalanan hız: F(x) = x − a·sin(2πnx)/(2πn); tekdüze artar, F(0)=0, F(1)=1. */
function wobble(x: number) {
  const a = 0.45;
  const n = 2;
  return x - (a * Math.sin(2 * Math.PI * n * x)) / (2 * Math.PI * n);
}

/**
 * `t` ms'deki ilerleme; hiç olay gelmemişse (yalnızca sessiz adımlar geçti) `null`. Sessiz bir adım
 * ilerlemeden sonra gelirse son değer korunur.
 */
export function progressAt(plan: VideoPlan, t: number): number | null {
  let at = 0;
  let last: number | null = null;
  for (const s of plan.steps) {
    if (t < at + s.ms) {
      if (s.silent) return last;
      const x = Math.max(0, (t - at) / s.ms);
      return s.from + (s.to - s.from) * (s.wobble ? wobble(x) : x);
    }
    at += s.ms;
    if (!s.silent) last = s.to;
  }
  return last;
}
