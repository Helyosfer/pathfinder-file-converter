import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { open } from '@tauri-apps/plugin-dialog';
import { revealItemInDir } from '@tauri-apps/plugin-opener';

export type Format =
  | 'png' | 'jpeg' | 'webp' | 'gif' | 'bmp' | 'tiff' | 'ico' | 'avif' | 'heic' | 'jxl' | 'svg' | 'pdf'
  | 'mp4' | 'mov' | 'mkv' | 'webm' | 'avi'
  | 'mp3' | 'wav' | 'flac' | 'ogg' | 'm4a'
  | 'docx' | 'doc' | 'odt' | 'rtf' | 'pptx' | 'xlsx';

export type Kind = 'image' | 'video' | 'audio' | 'pdf' | 'document';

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
}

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

/** `gpu_status`: ilk çağrıda sınanır, sonra arka uçta saklanır. */
export interface GpuStatus {
  available: boolean;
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
  thumbnails: boolean;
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

export type CompressMethod = 'lossless' | 'lossy' | 'resized';

export interface CompressResult {
  file: string;
  before: number;
  after: number;
  method: CompressMethod;
}

function channel(onProgress: (p: number) => void) {
  const ch = new Channel<number>();
  ch.onmessage = onProgress;
  return ch;
}

export const api = {
  inspect: (paths: string[]) => invoke<FileInfo[]>('inspect', { paths }),

  /**
   * Hata durumunda kısa bir kodla (`decode`, `readOnly` …) reddedilir. `outDir` `null` ise çıktı
   * kaynağın yanına yazılır.
   */
  convert(id: string, path: string, target: Format, outDir: string | null, onProgress: (p: number) => void) {
    return invoke<JobResult>('convert', { id, path, target, outDir, onProgress: channel(onProgress) });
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

  cancel: (id: string) => invoke<void>('cancel', { id }),

  getSettings: () => invoke<Settings>('get_settings'),

  /** Doğrulanmış ve kaydedilmiş ayarları döner (`jobs` düzeye göre düzeltilmiş olabilir). */
  saveSettings: (settings: Settings) => invoke<Settings>('save_settings', { settings }),

  scanSystem: () => invoke<SystemScan>('scan_system'),

  /** Video için ekran kartı durumu. İlk çağrı kartı sınar (bir saniyeden kısa); sonrası hemen döner. */
  gpuStatus: () => invoke<GpuStatus>('gpu_status'),

  thumbnail: (path: string) => invoke<ArrayBuffer>("thumbnail", { path }),

  async pickFiles(): Promise<string[]> {
    const picked = await open({ multiple: true, directory: false });
    return picked ?? [];
  },

  /** Klasör seçme penceresi; vazgeçilirse `null`. */
  async pickFolder(): Promise<string | null> {
    const picked = await open({ multiple: false, directory: true });
    return picked ?? null;
  },

  reveal: (path: string) => revealItemInDir(path),

  /** Derleme zamanı sürüm numarası (`Cargo.toml`). */
  appVersion: () => invoke<string>('app_version'),

  /** Yalnızca izin listesindeki harici bağlantıyı sistem tarayıcısında açar (U1). */
  openSupportLink: (kind: SupportLink) => invoke<void>('open_support_link', { kind }),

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
