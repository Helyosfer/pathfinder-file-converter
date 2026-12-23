import { useCallback, useRef, useState } from 'react';
import { api, type Openh264Error, type Openh264Status } from '../../lib/ipc';

/** Bileşen komutlarının bütün hata kodları; her birinin `openh264.errors.<kod>` çevirisi var. */
export const OPENH264_ERRORS = [
  'network',
  'tls',
  'timeout',
  'tooLarge',
  'hashMismatch',
  'busy',
  'cancelled',
  'write',
  'diskFull',
  'unsupported',
  'inUse',
  'unsafePath',
  'notInstalled',
  'internal',
] as const satisfies readonly Openh264Error[];

// Listede eksik kod kalırsa derleme durur.
type Missing = Exclude<Openh264Error, (typeof OPENH264_ERRORS)[number]>;
const complete: Missing extends never ? true : Missing = true;
void complete;

/** Cisco'nun `.bz2` dosyasının doğrulanmış boyutu (bayt); onay penceresinde gösterilir. */
export const DOWNLOAD_BYTES = 628_667;

/** Bilinmeyen ya da beklenmedik reddi `internal`'a indirger. */
export function errorCode(e: unknown): Openh264Error {
  return typeof e === 'string' && (OPENH264_ERRORS as readonly string[]).includes(e) ? (e as Openh264Error) : 'internal';
}

/** Bileşen kullanılabilir mi (kurulu, sağlam ve açık). */
export const usable = (s: Openh264Status | null) => s?.state === 'installed' && s.enabled;

/**
 * Bileşenin arayüz durumu; uygulama düzeyinde bir kez tutulur, Ayarlar ve dönüşüm penceresi paylaşır.
 * Hiçbir çağrı kendiliğinden yapılmaz: `refresh` (ağa çıkmaz) Ayarlar açılınca, `download` yalnızca
 * kişi onay penceresinde "İndir" deyince çağrılır.
 */
export function useOpenh264() {
  const [status, setStatus] = useState<Openh264Status | null>(null);
  /** Bu pencerenin başlattığı indirmenin ilerlemesi (0–1); indirme yoksa `null`. */
  const [progress, setProgress] = useState<number | null>(null);
  /** Son indirmenin hatası (`cancelled` dahil). */
  const [error, setError] = useState<Openh264Error | null>(null);
  const downloading = useRef(false);

  const refresh = useCallback(async () => {
    try {
      const s = await api.openh264Status();
      setStatus(s);
      return s;
    } catch {
      return null;
    }
  }, []);

  /** Yalnızca onay penceresinden çağrılır. Başarıda `true`. */
  const download = useCallback(async () => {
    if (downloading.current) return false;
    downloading.current = true;
    setError(null);
    setProgress(0);
    try {
      const s = await api.openh264Download((p) => setProgress(Math.min(1, Math.max(0, p))));
      setStatus(s);
      return true;
    } catch (e) {
      setError(errorCode(e));
      void refresh();
      return false;
    } finally {
      downloading.current = false;
      setProgress(null);
    }
  }, [refresh]);

  const cancel = useCallback(() => void api.openh264Cancel().catch(() => {}), []);

  /** Anahtar; hata olursa kodu döner. */
  const setEnabled = useCallback(async (enabled: boolean): Promise<Openh264Error | null> => {
    try {
      setStatus(await api.openh264SetEnabled(enabled));
      return null;
    } catch (e) {
      void refresh();
      return errorCode(e);
    }
  }, [refresh]);

  /** Kaldırma; hata olursa kodu döner (`inUse`, `busy` …). */
  const remove = useCallback(async (): Promise<Openh264Error | null> => {
    try {
      setStatus(await api.openh264Remove());
      setError(null);
      return null;
    } catch (e) {
      void refresh();
      return errorCode(e);
    }
  }, [refresh]);

  return { status, progress, downloading: progress !== null, error, refresh, download, cancel, setEnabled, remove };
}

export type Openh264 = ReturnType<typeof useOpenh264>;
