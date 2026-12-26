import type { CompressResult, EbookOptions, FileInfo, Format, JobResult, Kind, PageRef, PagesMode, Profile, Suggestion } from '../../lib/ipc';
import { formatLabel, KINDS } from '../settings/settings';
import { addSample, averageRemaining, remaining, type Sample } from './eta';

/** Bir dosyaya yapılacak iş: başka biçime dönüştürme, sınıra küçültme ya da PDF sayfalarını kaydetme. */
export type Task =
  /** `ebook`: e-kitap ayarlarıyla (yalnız hedef EPUB iken). */
  | { op: 'convert'; target: Suggestion; ebook?: EbookOptions }
  /** `to` `null` ise biçim kaynağınki kalır; `label` çıktı biçiminin adıdır. */
  | { op: 'compress'; maxBytes: number; to: Format | null; label: string }
  /** Sayfa düzenleyicisi; iş ilk kaynağın satırında görünür. `stamps`: kaynakların `PdfInfo.stamp`'leri. */
  | { op: 'pages'; sources: string[]; stamps: string[]; pages: PageRef[]; mode: PagesMode; label: string };

export type CompressTask = Extract<Task, { op: 'compress' }>;
export type PagesTask = Extract<Task, { op: 'pages' }>;

/** Biten işin sonucu; küçültmede `compress` öncesi/sonrası boyutları taşır. */
export interface Outcome extends JobResult {
  compress?: CompressResult;
}

/** Başlamış her işin zaman bilgisi. */
interface Timing {
  /** İşin istendiği an (ms); arka uçta sıraya girdiği an. */
  queuedAt: number;
  /** Arka uçta çalışmaya başladığı (ya da başladığı anlaşıldığı) an; geçen süre bundan sayılır. */
  beganAt?: number;
  /** Aynı anda süren işlerin topluluğu: hiçbir iş sürmüyorken başlayan iş yeni topluluk açar. */
  batch: number;
}

export type Job =
  | { state: 'idle' }
  /** `waitingForGpu`: iş ekran kartı sırasında (`queued`); arka uçta işlemci yeri tutmaz. */
  | ({ state: 'queued' | 'running'; waitingForGpu?: boolean; task: Task; progress: number; samples: Sample[] } & Timing)
  | ({ state: 'done'; task: Task; result: Outcome } & Timing)
  | ({ state: 'failed'; task: Task; error: string } & Timing)
  | ({ state: 'cancelled'; task: Task } & Timing);

export interface Item {
  /** Her denemede değişen iş kimliği; eski bir işin geç gelen sonucu yok sayılır. */
  id: string;
  info: FileInfo;
  job: Job;
}

export type Action =
  | { type: 'add'; infos: FileInfo[]; ids: string[] }
  /** `at`: olayın anı (ms, `Date.now()`); kalan süre tahmini için. */
  | { type: 'start'; path: string; id: string; task: Task; at?: number }
  | { type: 'progress'; id: string; progress: number; at?: number }
  /** İş ekran kartının boşalmasını bekliyor; sonraki ilerleme olayıyla biter. */
  | { type: 'gpuWaiting'; id: string }
  /** İşler arka uçta çalışmaya başladı (bkz. `startedIds`). */
  | { type: 'began'; ids: string[]; at: number }
  | { type: 'done'; id: string; result: Outcome }
  | { type: 'failed'; id: string; error: string }
  | { type: 'cancelled'; id: string }
  | { type: 'reset'; path: string }
  | { type: 'remove'; path: string }
  | { type: 'clearFinished'; tab: Tab };

type BusyJob = Extract<Job, { state: 'queued' | 'running' }>;

export const isBusy = (j: Job): j is BusyJob => j.state === 'queued' || j.state === 'running';
export const canConvert = (it: Item) => !it.info.error && it.info.targets.length > 0 && !isBusy(it.job);
/** Boşta bekleyen, dönüştürülebilir dosya. */
export const isPending = (it: Item) => canConvert(it) && it.job.state === 'idle';
export const isFinished = (it: Item) => !isBusy(it.job) && (it.job.state !== 'idle' || !!it.info.error);

export function reducer(items: Item[], a: Action): Item[] {
  switch (a.type) {
    case 'add': {
      const next = [...items];
      a.infos.forEach((info, i) => {
        const at = next.findIndex((it) => it.info.path === info.path);
        const fresh: Item = { id: a.ids[i], info, job: { state: 'idle' } };
        if (at === -1) next.push(fresh);
        // Aynı dosya yeniden bırakıldı: çalışmıyorsa bilgisi tazelenip başa döner.
        else if (!isBusy(next[at].job)) next[at] = fresh;
      });
      return next;
    }
    case 'start': {
      const others = items.filter((it) => it.info.path !== a.path);
      const last = Math.max(0, ...items.map((it) => ('batch' in it.job ? it.job.batch : 0)));
      const batch = others.some((it) => isBusy(it.job)) ? last : last + 1;
      return items.map((it) =>
        it.info.path === a.path
          ? {
              ...it,
              id: a.id,
              job: { state: 'queued', task: a.task, progress: 0, samples: [], queuedAt: a.at ?? 0, batch },
            }
          : it,
      );
    }
    case 'progress':
      return update(items, a.id, (j) => {
        if (!isBusy(j)) return j;
        // GPU kodlaması yarıda kaldıysa işlemci 0 ile baştan başlar.
        // Önceki kodlayıcının hızını yeni süre tahminine katma.
        if (a.progress === 0 && j.progress > 0) return { ...j, progress: 0, samples: [] };
        const progress = Math.max(j.progress, a.progress);
        const at = a.at ?? 0;
        return {
          ...j,
          state: 'running',
          waitingForGpu: false,
          progress,
          beganAt: j.beganAt ?? at,
          // Başlangıçtaki 0 olayı yalnızca işin çalıştığını bildirir; hız tahminine girmez (ön
          // okuma ve palet geçişi gerçek ilerleme değildir).
          samples: progress > 0 ? addSample(j.samples, { t: at, p: progress }) : j.samples,
        };
      });
    case 'gpuWaiting':
      // Hazırlıkta (ön okuma) gelen ilerleme sıfırlanır: bekleyen iş ilerliyor görünmesin, geçen
      // süre ve hız tahmini iş gerçekten başlayınca sayılsın.
      return update(items, a.id, (j) =>
        isBusy(j) ? { ...j, state: 'queued', waitingForGpu: true, progress: 0, samples: [], beganAt: undefined } : j,
      );
    case 'began': {
      const ids = new Set(a.ids);
      return items.map((it) =>
        ids.has(it.id) && isBusy(it.job) && it.job.beganAt === undefined
          ? { ...it, job: { ...it.job, beganAt: a.at } }
          : it,
      );
    }
    case 'done':
      return update(items, a.id, (j) => (isBusy(j) ? { ...timing(j), state: 'done', task: j.task, result: a.result } : j));
    case 'failed':
      return update(items, a.id, (j) => (isBusy(j) ? { ...timing(j), state: 'failed', task: j.task, error: a.error } : j));
    case 'cancelled':
      return update(items, a.id, (j) => (isBusy(j) ? { ...timing(j), state: 'cancelled', task: j.task } : j));
    case 'reset':
      return items.map((it) => (it.info.path === a.path && !isBusy(it.job) ? { ...it, job: { state: 'idle' } } : it));
    case 'remove':
      return items.filter((it) => it.info.path !== a.path || isBusy(it.job));
    case 'clearFinished':
      return items.filter((it) => !isFinished(it) || (a.tab !== 'all' && category(it.info) !== a.tab));
  }
}

const timing = (j: Timing): Timing => ({ queuedAt: j.queuedAt, beganAt: j.beganAt, batch: j.batch });

function update(items: Item[], id: string, f: (j: Job) => Job): Item[] {
  return items.map((it) => (it.id === id ? { ...it, job: f(it.job) } : it));
}

// --- Sekmeler ---

export type Tab = 'all' | Kind | 'gif';
export const TABS: Tab[] = ['all', ...KINDS, 'gif'];

export const category = (info: FileInfo) => info.format === 'gif' ? 'gif' : info.kind;

/** Sekmedeki dosyalar. Tanınmayan dosyalar (türü yok) yalnızca "Tümü"de görünür. */
export const inTab = (items: Item[], tab: Tab) => (tab === 'all' ? items : items.filter((it) => category(it.info) === tab));

export function tabCounts(items: Item[]): Record<Tab, number> {
  const c = Object.fromEntries(TABS.map((t) => [t, 0])) as Record<Tab, number>;
  for (const it of items) {
    c.all += 1;
    const key = category(it.info);
    if (key) c[key] += 1;
  }
  return c;
}

/** Bir sekmedeki bölümler: "Tümü"de tür başına bir bölüm (sekme sırasıyla), tanınmayanlar en sonda. */
export function sections(items: Item[], tab: Tab): { kind: Kind | null; items: Item[] }[] {
  if (tab !== 'all') {
    const own = inTab(items, tab);
    return own.length > 0 ? [{ kind: tab === 'gif' ? 'image' : tab, items: own }] : [];
  }
  const out: { kind: Kind | null; items: Item[] }[] = KINDS.map((kind) => ({
    kind,
    items: items.filter((it) => it.info.kind === kind),
  }));
  out.push({ kind: null, items: items.filter((it) => !it.info.kind) });
  return out.filter((s) => s.items.length > 0);
}

/**
 * Bekleyen dönüştürülebilir dosyaların hepsinin desteklediği hedefler; her dosyadaki sırası
 * toplanarak sıralanır (çoğunun üst sıralarda gördüğü hedef başa gelir).
 */
export function commonTargets(items: Item[]): Suggestion[] {
  const pending = items.filter(isPending);
  if (pending.length < 2) return [];
  const score = new Map<Format, { s: Suggestion; sum: number; n: number }>();
  for (const it of pending) {
    it.info.targets.forEach((t, i) => {
      const e = score.get(t.format) ?? { s: t, sum: 0, n: 0 };
      // "SRT (UTF-8)" yalnız hepsi kendi biçiminde yeniden yazılacaksa.
      if (t.label.length < e.s.label.length) e.s = t;
      e.sum += i;
      e.n += 1;
      score.set(t.format, e);
    });
  }
  return [...score.values()]
    .filter((e) => e.n === pending.length)
    .sort((a, b) => a.sum - b.sum)
    .map((e, i) => ({ ...e.s, top: i < 3 }));
}

// --- Küçültme ---

/** Küçültmenin yazabildiği biçimler (sözleşme). Başkaları, biçim istenmemişse JPG olur. */
export const COMPRESS_WRITABLE: Format[] = ['png', 'jpeg', 'webp', 'avif'];

/** Küçültülebilen türler: resimler ve PDF'ler (taranmış belgelerin sayfa resimleri). */
export const compressKinds: Kind[] = ['image', 'pdf'];

/** Küçültülen dosyanın biçimi; `to`: istenen (bkz. `compressTask`). */
export const compressedAs = (info: FileInfo, to: Format | null): Format =>
  to ?? (info.format && (['pdf', 'gif', ...COMPRESS_WRITABLE] as Format[]).includes(info.format) ? info.format : 'jpeg');

/**
 * `to`: istenen biçim; kaynağınkiyle aynıysa ya da istenmemişse `null`. O zaman biçim korunur, kaynak
 * yazılamıyorsa (HEIC, TIFF …) JPG olur ve zaten sınırın altındaki dosyaya dokunulmaz (arka uç karar
 * verir). PDF her zaman PDF kalır: yalnızca sayfa resimleri yeniden sıkıştırılır, metin ve bağlantılar
 * korunur. Hareketli GIF hareketli kalır, hareketsizi JPG olur.
 */
export function compressTask(info: FileInfo, maxBytes: number, want: Format | null = null): CompressTask {
  if (info.format === 'pdf') return { op: 'compress', maxBytes, to: null, label: info.label ?? formatLabel('pdf') };
  const to = want === info.format ? null : want;
  const as = compressedAs(info, to);
  const label = as === info.format ? (info.label ?? formatLabel(as)) : formatLabel(as);
  return { op: 'compress', maxBytes, to, label };
}

/** SVG çizimi küçültülmez; arka uç reddeder. */
const shrinks = (info: FileInfo) => !!info.kind && compressKinds.includes(info.kind) && info.format !== 'svg';

export const canCompress = (it: Item) => isPending(it) && shrinks(it.info);

/**
 * Sınıra sığmayan küçültmeden sonra "JPG olarak küçült" önerilir mi: yalnızca zaten JPG'ye
 * küçültülmeyen resimlerde (PDF'in biçimi değişmez; sığmayan GIF hareketlidir, JPG'de hareketi kaybolurdu).
 */
export const offersJpg = (task: CompressTask, info: FileInfo) =>
  info.kind === 'image' && info.format !== 'gif' && compressedAs(info, task.to) !== 'jpeg';

// --- Profiller ---

/** Boyut sınırıyla birlikte kullanılamayan resim hedefi, varsa. */
export function incompatibleImageTarget(profile: Profile): Format | null {
  const target = profile.targets.image;
  return profile.maxBytes && target && !COMPRESS_WRITABLE.includes(target) ? target : null;
}

/**
 * Profili uygulayınca başlayacak işler: boştaki her dosya, türünün profil hedefine dönüştürülür.
 * Profilde boyut sınırı varsa resimler ve PDF'ler dönüştürülmez, hedef sınıra küçültülür (PDF'in
 * biçimi değişmez). Küçültmede resim hedefi isteğe bağlıdır. Desteklenmeyen hedefler ve sınır
 * varken SVG atlanır.
 */
export function profilePlan(items: Item[], profile: Profile): { path: string; task: Task }[] {
  const plan: { path: string; task: Task }[] = [];
  const skipImages = incompatibleImageTarget(profile) !== null;
  for (const it of items) {
    if (!isPending(it) || !it.info.kind) continue;
    if (skipImages && it.info.kind === 'image') continue;
    const want = profile.targets[it.info.kind] ?? null;
    if (compressKinds.includes(it.info.kind) && profile.maxBytes) {
      if (shrinks(it.info)) plan.push({ path: it.info.path, task: compressTask(it.info, profile.maxBytes, want) });
      continue;
    }
    const target = want && it.info.targets.find((t) => t.format === want);
    if (target) plan.push({ path: it.info.path, task: { op: 'convert', target } });
  }
  return plan;
}

/** İşin çıktı biçiminin adı (ilerleme ve iptal metinleri için). */
export const taskLabel = (t: Task) => (t.op === 'convert' ? t.target.label : t.label);

/** Kaç PDF'in sayfalarını birleştiriyor (başka işlerde 0). */
export const mergedFiles = (t: Task) => (t.op === 'pages' ? new Set(t.pages.map((p) => p.source)).size : 0);

/** Kaynak dosyanın kendisinden gelen hatalar. */
const SOURCE_ERRORS = new Set(['notFound', 'directory', 'permission', 'io', 'read', 'empty', 'unknown', 'unsupported', 'decode', 'encrypted', 'adobeForm']);

/** İş ilk dosyanın satırında görünür; sorun ise sayfası alınan ötekilerden birinde olabilir. */
export const anyFileFailed = (t: Task, error: string) =>
  t.op === 'pages' && t.pages.some((p) => p.source > 0) && SOURCE_ERRORS.has(error);

// --- Süren işler ---

/**
 * Arka uçta gerçekten çalışan işler. Arka uç, iş sınırından geçen işe hemen 0 ilerlemesi gönderir;
 * eski arka uçlarda (ya da olay gecikirse) ilk ilerleme olayına kadar
 * (ön okuma, GIF'in palet geçişi) iş "sırada" görünür. Arka uç işleri istendikleri sırayla ve en
 * çok `limit` tanesini aynı anda çalıştırdığından (semafor), olay gelmiş işler kesin çalışıyordur,
 * kalan yerleri en önce istenen bekleyen işler doldurur.
 */
export function startedIds(items: Item[], limit: number): Set<string> {
  const busy = items.filter((it): it is Item & { job: BusyJob } => isBusy(it.job));
  const out = new Set(busy.filter((it) => it.job.state === 'running').map((it) => it.id));
  const waiting = busy
    .filter((it) => it.job.state === 'queued' && !it.job.waitingForGpu)
    .sort((a, b) => a.job.queuedAt - b.job.queuedAt);
  for (const it of waiting) {
    if (out.size >= Math.max(1, limit)) break;
    out.add(it.id);
  }
  return out;
}

export interface BatchSummary {
  total: number;
  /** Biten (başarılı, hatalı ya da iptal edilmiş) iş sayısı. */
  finished: number;
  busy: number;
  /**
   * Bitmiş oran, dosya boyutuyla ağırlıklı (büyük dosya uzun sürer). Hatayla ya da iptalle biten
   * dosyalar hesaba girmez: hemen biten bir hata işin yarısı bitti izlenimi vermesin.
   */
  fraction: number;
  /** Topluluğun ilk işinin istendiği an. */
  startedAt: number;
}

/** Süren topluluğun dosyaları (verilen dosyalar içinde); hiçbir iş sürmüyorsa boş. */
function batchMembers(items: Item[]): Item[] {
  const busy = items.filter((it) => isBusy(it.job));
  if (busy.length === 0) return [];
  const batch = Math.max(...busy.map((it) => (isBusy(it.job) ? it.job.batch : 0)));
  return items.filter((it) => 'batch' in it.job && it.job.batch === batch);
}

/** Süren topluluğun özeti (verilen dosyalar içinde); hiçbir iş sürmüyorsa `null`. */
export function batchSummary(items: Item[]): BatchSummary | null {
  const members = batchMembers(items);
  if (members.length === 0) return null;
  let weight = 0;
  let done = 0;
  let startedAt = Infinity;
  for (const it of members) {
    const j = it.job as Exclude<Job, { state: 'idle' }>;
    startedAt = Math.min(startedAt, j.queuedAt);
    if (j.state === 'failed' || j.state === 'cancelled') continue;
    const w = Math.max(1, it.info.size);
    weight += w;
    done += w * (isBusy(j) ? j.progress : 1);
  }
  const running = members.filter((it) => isBusy(it.job)).length;
  return {
    total: members.length,
    finished: members.length - running,
    busy: running,
    fraction: weight > 0 ? done / weight : 0,
    startedAt,
  };
}

/**
 * Topluluğun kalan süresi (sn); bilinmiyorsa `null`. Sırada bekleyen yoksa en geç bitecek çalışan
 * işin kalan süresi (aynı anda çalışırlar); bekleyen varsa başlangıçtan beri ortalama hız (dosyalar
 * sırayla bitip başladığından anlık hız çok oynar).
 */
export function batchRemaining(items: Item[], started: Set<string>, now: number): number | null {
  const members = batchMembers(items);
  const summary = batchSummary(items);
  if (!summary) return null;
  const busy = members.filter((it) => isBusy(it.job));
  if (busy.every((it) => started.has(it.id))) {
    let most = 0;
    for (const it of busy) {
      const j = it.job as BusyJob;
      const r = j.state === 'running' ? remaining(j.samples, now) : null;
      if (r === null) return null;
      most = Math.max(most, r);
    }
    return most;
  }
  return averageRemaining(summary.fraction, now - summary.startedAt);
}
