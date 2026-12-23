import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { OPENH264_NOTICE, type Openh264Error } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Switch } from '../../ui/Segmented';
import { Bar } from '../convert/JobProgress';
import { ConfirmDownloadDialog, LicenseDialog, RemoveDialog } from './Openh264Dialogs';
import type { Openh264 } from './openh264';

type Open = null | 'confirm' | 'license' | 'remove';

/**
 * Ayarlar → "İsteğe bağlı bileşenler" → "H.264 video desteği". Durum, sürüm, indirme (onaylı),
 * ilerleme ve iptal, açma/kapama anahtarı ve yanında Cisco'nun zorunlu metni, lisans, kaldırma.
 */
export function Openh264Settings({ h264 }: { h264: Openh264 }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState<Open>(null);
  const [switchError, setSwitchError] = useState<Openh264Error | null>(null);
  const close = () => setOpen(null);
  const { status, progress, error } = h264;
  const state = status?.state ?? 'notInstalled';
  const busy = progress !== null || state === 'downloading';
  const installed = state === 'installed' && !busy;
  const pct = progress === null ? null : Math.round(progress * 100);

  const label = busy
    ? pct === null
      ? t('openh264.state.downloading')
      : t('openh264.state.downloadingPct', { pct })
    : state === 'installed'
      ? t(status?.enabled ? 'openh264.state.on' : 'openh264.state.off')
      : t(`openh264.state.${state}`);

  const toggle = async (on: boolean) => {
    setSwitchError(await h264.setEnabled(on));
  };

  // İndirme başlayınca odak "İndirmeyi iptal et"e geçer (açan düğme kaybolur).
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [focusCancel, setFocusCancel] = useState(false);
  useEffect(() => {
    if (focusCancel && cancelRef.current) {
      cancelRef.current.focus();
      setFocusCancel(false);
    }
  }, [focusCancel, progress]);

  const download = () => {
    close();
    setFocusCancel(true);
    void h264.download();
  };

  const offerDownload = !busy && (state === 'notInstalled' || state === 'broken');

  return (
    <div className="rounded-xl border border-line bg-bg/60 p-3.5">
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
        <h4 className="text-[13px] font-medium text-text">{t('openh264.name')}</h4>
        <span className={`text-xs ${state === 'broken' && !busy ? 'text-danger' : 'text-text-2'}`}>{label}</span>
        {installed && status?.version && (
          <span className="ml-auto text-xs text-text-3 tabular-nums">{t('openh264.version', { version: status.version })}</span>
        )}
      </div>

      {(state === 'notInstalled' || state === 'broken') && !installed && (
        <p className="mt-1.5 text-xs leading-relaxed text-text-3">{t('openh264.intro')}</p>
      )}

      {installed && (
        <div className="mt-2.5 flex items-start gap-3">
          <Switch label={t('openh264.use')} checked={!!status?.enabled} onChange={(on) => void toggle(on)} />
          {/* Cisco lisansı koşul 3: anahtarın yanında, çevrilmeden. */}
          <span lang="en" className="text-xs leading-5 text-text-2">
            {OPENH264_NOTICE}
          </span>
        </div>
      )}
      {installed && switchError && (
        <p role="alert" className="mt-2 text-xs text-danger">
          {t(`openh264.errors.${switchError}`)}
        </p>
      )}

      {busy && (
        <div className="mt-3 flex items-center gap-3">
          <Bar
            mode={pct === null ? 'indeterminate' : 'determinate'}
            pct={pct ?? 0}
            label={t('openh264.progress')}
            className="min-w-0 flex-1"
          />
          {progress !== null && (
            <Button ref={cancelRef} variant="ghost" className="h-7 px-2 text-xs" onClick={h264.cancel}>
              {t('openh264.cancel')}
            </Button>
          )}
        </div>
      )}

      {!busy && error && (
        <div className="mt-2.5 flex flex-wrap items-center gap-2">
          {error === 'cancelled' ? (
            <p role="status" className="text-xs text-text-3">
              {t('openh264.errors.cancelled')}
            </p>
          ) : (
            <p role="alert" className="text-xs text-danger">
              {t(`openh264.errors.${error}`)}
            </p>
          )}
          {state !== 'installed' && state !== 'unsupported' && error !== 'cancelled' && (
            <Button variant="secondary" className="h-7 px-2.5 text-xs" onClick={() => setOpen('confirm')}>
              {t('openh264.retry')}
            </Button>
          )}
        </div>
      )}

      {state !== 'unsupported' && (
        <div className="mt-3 flex flex-wrap gap-2">
          {offerDownload && !(error && error !== 'cancelled') && (
            <Button variant="secondary" className="h-8 text-xs" onClick={() => setOpen('confirm')}>
              {state === 'broken' ? t('openh264.downloadAgain') : t('openh264.download')}
            </Button>
          )}
          <Button variant="ghost" className="h-8 text-xs" onClick={() => setOpen('license')}>
            {t('openh264.license')}
          </Button>
          {(installed || (state === 'broken' && !busy)) && (
            <Button variant="ghost" className="h-8 text-xs" onClick={() => setOpen('remove')}>
              {t('openh264.remove')}
            </Button>
          )}
        </div>
      )}

      {open === 'confirm' && <ConfirmDownloadDialog onConfirm={download} onClose={close} />}
      {open === 'license' && <LicenseDialog onClose={close} />}
      {open === 'remove' && <RemoveDialog onRemove={h264.remove} onClose={close} />}
    </div>
  );
}
