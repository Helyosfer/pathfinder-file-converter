// Uzun işler için kalan süre ve donma tahmini. Hepsi saf işlev: zaman (`t`, `now`) ms olarak
// dışarıdan verilir, böylece test edilebilir ve aynı girdiye aynı sonucu verir.
//
// Yöntem: son `WINDOW_MS` içindeki ilerlemeden hız (pencere başındaki örnekten son örneğe), kalan
// = (1 − p) / hız − son olaydan beri geçen süre. Pencere, işin aşamaları arasındaki hız değişimine
// (ör. videodan MP3: önce hızlı ffmpeg, sonra yavaş kodlayıcı) en geç bu sürede uyar; işin başındaki
// sıçrama (GIF'te palet geçişinden sonra 0,3) ilk örnek olduğu için hıza katılmaz. Gösterilen değer
// `settle` ile bir çapaya bağlanır: küçük dalgalanmalarda zıplamaz, kendi kendine geri sayar.

export interface Sample {
  /** ms */
  t: number;
  /** 0–1 */
  p: number;
}

/** Hız penceresi. */
export const WINDOW_MS = 20_000;
/** Tahmin için örnekler arasında gereken en kısa süre ve en az ilerleme. */
export const MIN_SPAN_MS = 3_000;
export const MIN_PROGRESS = 0.02;
/** Bu kadar olaysız geçerse iş "duraksıyor" sayılır (olaylar seyrekse daha uzun). */
export const STALL_MS = 6_000;

/** Yalnızca ileri giden örnekleri ekler; pencereden eskileri atar, pencere başı için bir tane bırakır. */
export function addSample(samples: Sample[], s: Sample): Sample[] {
  const last = samples.at(-1);
  if (last && s.p <= last.p) return samples;
  const next = [...samples, s];
  const edge = s.t - WINDOW_MS;
  let ref = 0;
  while (ref + 1 < next.length && next[ref + 1].t <= edge) ref += 1;
  return ref > 0 ? next.slice(ref) : next;
}

/** Kalan saniye; ilk saniyelerde ya da ilerleme çok azken `null` ("hesaplanıyor"). */
export function remaining(samples: Sample[], now: number): number | null {
  if (samples.length < 2) return null;
  const last = samples.at(-1)!;
  const edge = last.t - WINDOW_MS;
  let ref = samples[0];
  for (const s of samples) if (s.t <= edge) ref = s;
  const span = last.t - ref.t;
  const dp = last.p - ref.p;
  if (span < MIN_SPAN_MS || dp < MIN_PROGRESS) return null;
  const rate = dp / span; // ms başına
  return Math.max(0, (1 - last.p) / rate - (now - last.t)) / 1000;
}

/** Son olaydan beri olağan aralığın çok üstünde süre geçti mi. */
export function isStalled(samples: Sample[], now: number): boolean {
  if (samples.length === 0) return false;
  const gaps = samples
    .slice(1)
    .map((s, i) => s.t - samples[i].t)
    .sort((a, b) => a - b);
  const typical = gaps.length > 0 ? gaps[Math.floor(gaps.length / 2)] : 0;
  return now - samples.at(-1)!.t > Math.max(STALL_MS, 3 * typical);
}

/** Gösterilen kalan sürenin çapası: `value` sn, `at` ms anında. */
export interface Anchor {
  value: number;
  at: number;
}

/** Çapanın `now` anında gösterdiği değer (kendi kendine geri sayar, sıfırın altına inmez). */
export const projected = (a: Anchor, now: number) => Math.max(0, a.value - (now - a.at) / 1000);

/**
 * Yeni tahmini çapayla karşılaştırır: geri sayımdan 3 sn'den ve %15'ten çok saparsa çapa yenilenir,
 * yoksa aynı çapa döner (gösterilen değer zıplamaz). Tahmin yoksa çapa da yok.
 */
export function settle(anchor: Anchor | null, raw: number | null, now: number): Anchor | null {
  if (raw === null) return null;
  if (anchor) {
    const shown = projected(anchor, now);
    if (Math.abs(raw - shown) <= Math.max(3, 0.15 * shown)) return anchor;
  }
  return { value: raw, at: now };
}

/**
 * Toplu iş için kalan saniye: başlangıçtan beri ortalama hızla. Toplu işte dosyalar sırayla
 * bitip başladığından anlık hız çok oynar; ortalama daha kararlıdır.
 */
export function averageRemaining(fraction: number, elapsedMs: number): number | null {
  if (fraction < MIN_PROGRESS || elapsedMs < 5_000) return null;
  return ((elapsedMs / 1000) * (1 - fraction)) / fraction;
}

export type Rounded =
  | { key: 'fewSeconds' }
  | { key: 'seconds'; count: number }
  | { key: 'minutes'; count: number }
  | { key: 'hours'; hours: number; minutes: number };

/** Okunur adımlar: 10 sn altı "birkaç saniye", 1 dk altı 5 sn'lik, 1 sa altı dakikalık, üstü 5 dk'lık. */
export function roundRemaining(seconds: number): Rounded {
  if (seconds < 10) return { key: 'fewSeconds' };
  if (seconds < 60) {
    const count = Math.ceil(seconds / 5) * 5;
    if (count < 60) return { key: 'seconds', count };
  }
  const minutes = Math.max(1, Math.round(seconds / 60));
  if (minutes < 60) return { key: 'minutes', count: minutes };
  let hours = Math.floor(minutes / 60);
  let rest = Math.round((minutes % 60) / 5) * 5;
  if (rest === 60) {
    hours += 1;
    rest = 0;
  }
  return { key: 'hours', hours, minutes: rest };
}

/** Geçen süre, kronometre gibi: 0:07, 1:05, 1:02:03. */
export function formatClock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}
