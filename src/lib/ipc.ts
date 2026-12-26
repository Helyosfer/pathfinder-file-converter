import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { revealItemInDir } from '@tauri-apps/plugin-opener';

export { OPENH264_NOTICE } from './openh264Notice';

export type Format =
  | 'png' | 'jpeg' | 'webp' | 'gif' | 'bmp' | 'tiff' | 'ico' | 'avif' | 'heic' | 'jxl' | 'svg' | 'pdf'
  | 'mp4' | 'mov' | 'mkv' | 'webm' | 'avi' | 'ts'
  | 'mp3' | 'wav' | 'flac' | 'ogg' | 'm4a'
  | 'docx' | 'doc' | 'odt' | 'ods' | 'rtf' | 'pptx' | 'xlsx' | 'epub'
  | 'srt' | 'vtt' | 'ass' | 'txt';

export type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'document' | 'subtitle';

export interface Suggestion {
  format: Format;
  label: string;
  /** Büyük düğme olarak gösterilecek ilk öneriler. */
  top: boolean;
}

export interface FileInfo {
  path: string;
  name: string;
  size: number;
  format: Format | null;
  label: string | null;
  kind: Kind | null;
  extMismatch: boolean;
  targets: Suggestion[];
  /** Dönüştürülemiyorsa nedeni; `errors.<kod>` çevirisiyle gösterilir. */
  error: string | null;
}

export interface JobResult {
  files: string[];
  /** Çok sayfalı çıktının klasörü. */
  dir: string | null;
  /** Çıktıda olmayan ya da farklı görünen şeyler; `row.note.<kod>`. */
  notes?: string[];
}

/**
 * `convert`'in bildirimi: ilerleme (0–1) ya da iş ekran kartı sırasını beklemeye başladığında
 * `gpuWaiting` (bekleme, sonraki ilerleme sayısıyla biter).
 */
export type JobEvent = number | 'gpuWaiting';

export type DropEvent = { type: 'over' } | { type: 'leave' } | { type: 'drop'; paths: string[] };

// --- Ayarlar ---

export type Lang = 'tr' | 'en';
export type PerfLevel = 'low' | 'medium' | 'high' | 'custom';

export interface Perf {
  level: PerfLevel;
  /** Tarama yapıldı ya da düzey elle seçildi. */
  configured: boolean;
  /** Aynı anda iş sayısı; düzeyden türetilir, `custom`'da elle. */
  jobs: number;
  /** Küçültme arama süresi (sn). */
  compressSeconds: number;
}

/**
 * "Ekran kartıyla hızlandır (video)": `auto` yalnızca ağır videolarda ya da yavaş işlemcide, `on`
 * her uygun işte (MP4/MOV/MKV, H.264), `off` hiç. Kart yoksa üçü de işlemciyle çalışır.
 */
export type HwVideo = 'auto' | 'on' | 'off';

export type GpuApi = 'nvenc' | 'vaapi' | 'vulkan';

/** `gpu_status`: ilk çağrıda sınanır, sonra arka uçta saklanır (kart meşgulse saklanmaz). */
export interface GpuStatus {
  available: boolean;
  /** Kart başka bir işte olduğundan sınanamadı; var olup olmadığı henüz bilinmiyor. */
  busy?: boolean;
  /** Kartın adı (ör. "AMD Radeon Graphics"). */
  name?: string;
  api?: GpuApi;
}

export interface Profile {
  id: string;
  name: string;
  /** Tür başına hedef biçim; olmayan tür profilde boştur. */
  targets: Partial<Record<Kind, Format>>;
  /** Resimler için en çok boyut (bayt). */
  maxBytes: number | null;
  outputDir: string | null;
}

/** Arayüzün görünüşü: klasör (varsayılan), kadran, sade. */
export type Look = 'folder' | 'dial' | 'plain';

export interface Settings {
  version: number;
  /** `null`: henüz seçilmedi (ilk açılış). */
  language: Lang | null;
  /** `null`: kaynağın yanına. */
  outputDir: string | null;
  perf: Perf;
  hwVideo: HwVideo;
  benchMs?: number;
  advanced: boolean;
  /** Konum, cihaz ve tarih bilgilerini çıktıda koru; yalnızca gelişmiş modda geçerli. */
  keepMetadata: boolean;
  hideCategoryTabs: boolean;
  look: Look;
  thumbnails: boolean;
  /**
   * İsteğe bağlı OpenH264 bileşeni açık mı. Salt okunur: `saveSettings` bu alanı değiştirmez;
   * yalnızca `openh264SetEnabled`, başarılı indirme ve kaldırma değiştirir.
   */
  openh264Enabled?: boolean;
  /** E-kitaba son yazılan yazar; boş metin: kişi önerilen adı sildi, yenisi önerilmez. */
  ebookAuthor?: string;
  profiles: Profile[];
  /** `Profile.id` */
  activeProfile: string | null;
}

export interface SystemScan {
  cores: number;
  memoryMb: number;
  benchMs: number;
  recommended: 'low' | 'medium' | 'high';
}

export type SupportLink = 'releases' | 'issues' | 'licenses';

/** İsteğe bağlı OpenH264 bileşeninin (Cisco'nun resmi ikilisi) durumu. */
export type Openh264State = 'notInstalled' | 'downloading' | 'installed' | 'broken' | 'unsupported';

/** Bileşen komutlarının hata kodları (`errors.<kod>` gibi çevrilir). */
export type Openh264Error =
  | 'network'
  | 'tls'
  | 'timeout'
  | 'tooLarge'
  | 'hashMismatch'
  | 'busy'
  | 'cancelled'
  | 'write'
  | 'diskFull'
  | 'unsupported'
  | 'inUse'
  | 'unsafePath'
  | 'notInstalled'
  | 'internal';

export interface Openh264Status {
  state: Openh264State;
  /** Ayarlardaki anahtar; kullanılması için ayrıca `installed` olmalı. */
  enabled: boolean;
  /** Kurulu sürüm; kurulu değilse `null`. */
  version: string | null;
  /** İndirilecek (uygulamaya gömülü) sürüm. */
  availableVersion: string;
  /** Bu oturumdaki son indirme hatası. */
  lastError: Openh264Error | null;
}

// --- PDF sayfaları ---

export interface PdfPage {
  /** Göründüğü boyut (punto); sayfanın kendi dönüşü uygulanmış. */
  width: number;
  height: number;
  /** `pdfThumbs`'a verilecek sıra; sayfa çizilemiyorsa `null`. */
  thumb: number | null;
}

export interface PdfInfo {
  pages: PdfPage[];
  /** Dijital imzası var: kaydedilen dosyada geçerli olmaz. */
  signed: boolean;
  /** İçeriğin özeti: dosya değişince değişir; `pdfSave`'e geri verilir. */
  stamp: string;
}

/** Çıktının bir sayfası. `source`: kaynak listesindeki, `page`: kaynaktaki sıra (0'dan). */
export interface PageRef {
  source: number;
  page: number;
  /** Eklenecek dönüş, saat yönünde: 0, 90, 180, 270. */
  rotate: number;
}

/** `single`: hepsi tek PDF'e, `each`: her sayfa kendi PDF'ine (bir klasöre). */
export type PagesMode = 'single' | 'each';

/** Küçük resim (veri adresi); sayfa çizilemediyse `src` `null`. */
export interface PdfThumb {
  page: number;
  src: string | null;
}

/** `frames` ve `framesResized` yalnız hareketli GIF'te: karelerin bir bölümü atıldı. */
export type CompressMethod = 'lossless' | 'lossy' | 'resized' | 'frames' | 'framesResized';

export interface CompressResult {
  file: string;
  before: number;
  after: number;
  method: CompressMethod;
}

// --- E-kitap ayarları ---

/** Kitap nerelerden bölünür (`pf_office::ChapterLayout`). */
export type EbookLayout = 'auto' | 'topHeading' | 'everyHeading' | 'pageBreaks' | 'single';

/** `null` bırakılanı belge belirler. */
export interface EbookOptions {
  title: string | null;
  author: string | null;
  /** Dil kodu (`tr`, `en-US`). */
  language: string | null;
  /** Kapak resminin yolu. */
  cover: string | null;
  chapters: EbookLayout;
}

export interface EbookChapters {
  /** Bütün bölümler; 0 ise kitap tek parçadır. */
  count: number;
  /** Baştan en çok 500 tanesi. */
  items: { title: string; level: number }[];
}

/** Ayar penceresinin ilk hâli: belgeden önerilenler. */
export interface EbookPreview {
  title: string;
  author: string | null;
  /** Bilinmiyorsa `und`. */
  language: string;
  /** Belgenin başında resim var: kapak seçilmezse kapak odur. */
  ownCover: boolean;
  /** O resmin küçük hâli (JPEG); çizilemediyse `null`. */
  cover: number[] | null;
  /** Kitap şimdi yazılsa alacağı ad (`hikaye (1).epub`): var olan dosyanın üzerine yazılmaz. */
  file: string;
  chapters: Record<EbookLayout, EbookChapters>;
}

export interface EbookCover {
  /** Resmin kendi boyu. */
  width: number;
  height: number;
  /** Küçük hâli (JPEG). */
  image: number[];
}

const PICTURES = ['jpg', 'jpeg', 'png', 'webp', 'heic', 'heif', 'avif', 'jxl', 'gif', 'bmp', 'tif', 'tiff', 'ico', 'svg'];

function channel<T = number>(onEvent: (e: T) => void) {
  const ch = new Channel<T>();
  ch.onmessage = onEvent;
  return ch;
}

export const api = {
  inspect: (paths: string[]) => invoke<FileInfo[]>('inspect', { paths }),

  /**
   * Hata durumunda kısa bir kodla (`decode`, `readOnly` …) reddedilir. `outDir` `null` ise çıktı
   * kaynağın yanına yazılır.
   */
  convert(id: string, path: string, target: Format, outDir: string | null, onEvent: (e: JobEvent) => void) {
    return invoke<JobResult>('convert', { id, path, target, outDir, onProgress: channel(onEvent) });
  },

  /**
   * Resmi en çok `maxBytes` bayta küçültür. `to` `null` ise biçim kaynağınki kalır. Kodlar:
   * `alreadySmall`, `cannotReach`, `unsupported` ve dönüşümdekiler.
   */
  compress(
    id: string,
    path: string,
    maxBytes: number,
    to: Format | null,
    outDir: string | null,
    onProgress: (p: number) => void,
  ) {
    return invoke<CompressResult>('compress', { id, path, maxBytes, to, outDir, onProgress: channel(onProgress) });
  },

  /** E-kitap ayarlarının ilk hâli; `outDir` `convert`teki gibi. Kodlar `convert`tekiler gibidir. */
  ebookPreview: (path: string, outDir: string | null) => invoke<EbookPreview>('ebook_preview', { path, outDir }),

  /** Kapak olarak seçilen resmin küçük hâli; açılamayan resimde reddedilir. */
  ebookCover: (path: string) => invoke<EbookCover>('ebook_cover', { path }),

  /** Belgeyi verilen ayarlarla e-kitaba çevirir; `convert` gibi. Ek kod: `cover`. */
  createEbook(id: string, path: string, options: EbookOptions, outDir: string | null, onEvent: (e: JobEvent) => void) {
    return invoke<JobResult>('create_ebook', { id, path, options, outDir, onProgress: channel(onEvent) });
  },

  cancel: (id: string) => invoke<void>('cancel', { id }),

  /** PDF'in sayfaları. Kodlar: `encrypted`, `decode` ve okuma hataları. */
  pdfInfo: (path: string) => invoke<PdfInfo>('pdf_info', { path }),

  /** Sayfaların küçük resimleri (uzun kenar `side` piksel); hazır olan hemen gelir. */
  pdfThumbs: (id: string, path: string, pages: number[], side: number, onThumb: (t: PdfThumb) => void) =>
    invoke<void>('pdf_thumbs', { id, path, pages, side, onThumb: channel(onThumb) }),

  /**
   * Sayfaları kaydeder. Çıktı ilk kaynağın adını alır; var olan dosyanın üzerine yazılmaz. `stamps`:
   * kaynakların `PdfInfo.stamp`'leri; dosya o zamandan beri değiştiyse `changed` ile reddedilir.
   */
  pdfSave(
    id: string,
    sources: string[],
    stamps: string[],
    pages: PageRef[],
    mode: PagesMode,
    outDir: string | null,
    onProgress: (p: number) => void,
  ) {
    return invoke<JobResult>('pdf_save', { id, sources, stamps, pages, mode, outDir, onProgress: channel(onProgress) });
  },

  getSettings: () => invoke<Settings>('get_settings'),

  /** Doğrulanmış ve kaydedilmiş ayarları döner (`jobs` düzeye göre düzeltilmiş olabilir). */
  saveSettings: (settings: Settings) => invoke<Settings>('save_settings', { settings }),

  scanSystem: () => invoke<SystemScan>('scan_system'),

  /** Video için ekran kartı durumu. İlk çağrı kartı sınar (bir saniyeden kısa); sonrası hemen döner. */
  gpuStatus: () => invoke<GpuStatus>('gpu_status'),

  thumbnail: (path: string) => invoke<ArrayBuffer>("thumbnail", { path }),

  /** Dosya seçme penceresi. `name`: bütün dosyaları gösteren süzgecin adı; verilmezse Windows İngilizce yazar. */
  async pickFiles(name: string): Promise<string[]> {
    const picked = await open({ multiple: true, directory: false, filters: [{ name, extensions: ['*'] }] });
    return picked ?? [];
  },

  /** Tek resim seçme penceresi (`name`: süzgecin adı); vazgeçilirse `null`. */
  async pickPicture(name: string): Promise<string | null> {
    // GTK süzgeci büyük harfli uzantıyı ayrı sayar (iPhone: `IMG_0001.HEIC`).
    const extensions = [...PICTURES, ...PICTURES.map((e) => e.toUpperCase())];
    const picked = await open({ multiple: false, directory: false, filters: [{ name, extensions }] });
    return picked ?? null;
  },

  /** Klasör seçme penceresi; vazgeçilirse `null`. */
  async pickFolder(): Promise<string | null> {
    const picked = await open({ multiple: false, directory: true });
    return picked ?? null;
  },

  async pickPdfs(): Promise<string[]> {
    // Linux'un dosya seçicisi büyük ve küçük harfi ayırır; tarayıcılar `SCAN0001.PDF` yazar.
    const picked = await open({ multiple: true, directory: false, filters: [{ name: 'PDF', extensions: ['pdf', 'PDF'] }] });
    return picked ?? [];
  },

  reveal: (path: string) => revealItemInDir(path),

  /** Derleme zamanı sürüm numarası (`Cargo.toml`). */
  appVersion: () => invoke<string>('app_version'),

  /** Yalnızca izin listesindeki harici bağlantıyı sistem tarayıcısında açar (U1). */
  openSupportLink: (kind: SupportLink) => invoke<void>('open_support_link', { kind }),

  /** OpenH264 bileşeninin durumu. Ağa çıkmaz; kurulu dosyanın hash'ini yeniden denetler. */
  openh264Status: () => invoke<Openh264Status>('openh264_status'),

  /**
   * Cisco'dan indirir, doğrular ve kurar (ayrı süreçte); başarıda bileşen açılır. YALNIZCA kullanıcı
   * "Cisco'dan indir" deyip onay penceresini kabul ettikten sonra çağrılmalı. İlerleme 0–1.
   * Hata kodları: `Openh264Error`.
   */
  openh264Download: (onProgress: (p: number) => void) =>
    invoke<Openh264Status>('openh264_download', { onProgress: channel(onProgress) }),

  /** Süren indirmeyi iptal eder; yarım dosya kalmaz. */
  openh264Cancel: () => invoke<void>('openh264_cancel'),

  /** Bileşeni açar/kapatır. Açmak için kurulu olmalı (`notInstalled`). */
  openh264SetEnabled: (enabled: boolean) => invoke<Openh264Status>('openh264_set_enabled', { enabled }),

  /** Bileşeni kaldırır ve kapatır (`inUse`: dönüşüm sürüyor, `busy`: indirme sürüyor). */
  openh264Remove: () => invoke<Openh264Status>('openh264_remove'),

  /** Cisco BINARY_LICENSE metninin tamamı. */
  openh264License: () => invoke<string>('openh264_license'),

  /** Pencereye sürüklenen dosyalar. Dinlemeyi bırakan işlevi döner. */
  onDrop(handler: (e: DropEvent) => void): Promise<() => void> {
    return getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === 'over' || payload.type === 'enter') handler({ type: 'over' });
      else if (payload.type === 'leave') handler({ type: 'leave' });
      else if (payload.type === 'drop') handler({ type: 'drop', paths: payload.paths });
    });
  },
};

export type Api = typeof api;
