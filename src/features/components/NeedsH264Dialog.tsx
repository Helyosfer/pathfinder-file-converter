import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../../ui/Button';
import { Dialog } from '../../ui/Dialog';
import { Bar } from '../convert/JobProgress';
import { ConfirmDownloadDialog } from './Openh264Dialogs';
import { usable, type Openh264 } from './openh264';

type Step = 'ask' | 'confirm' | 'progress';

/**
 * Dönüşüm `needsH264` ile bitince (toplu işte bir kez) çıkan pencere. Bileşenin durumuna göre:
 * yoksa "İndir" (aynı onay penceresinden geçer), kapalıysa "Aç", bozuksa "Yeniden indir". Hiçbir şey
 * kişinin tıklaması olmadan indirilmez ya da açılmaz. Başarıda `onResolved` bekleyen satırları
 * yeniden kuyruğa alır.
 */
export function NeedsH264Dialog({
  h264,
  onDismiss,
  onResolved,
}: {
  h264: Openh264;
  onDismiss: () => void;
  onResolved: () => void;
}) {
  const { t } = useTranslation();
  const body = useId();
  const [checked, setChecked] = useState(false);
  const [step, setStep] = useState<Step>(h264.downloading ? 'progress' : 'ask');
  const [enableError, setEnableError] = useState<string | null>(null);
  const [enabling, setEnabling] = useState(false);
  const { refresh, status, downloading, error, progress } = h264;

  // Durum sorgusu ağa çıkmaz; pencerede doğru seçeneği göstermek için.
  useEffect(() => {
    void refresh().finally(() => setChecked(true));
  }, [refresh]);

  // İndirme bitince: bileşen kullanılabilirse bekleyen satırlar yeniden kuyruğa girer.
  const sawDownload = useRef(downloading);
  useEffect(() => {
    if (step !== 'progress') return;
    if (downloading) {
      sawDownload.current = true;
    } else if (sawDownload.current) {
      sawDownload.current = false;
      if (usable(status)) onResolved();
    }
  }, [step, downloading, status, onResolved]);

  if (!checked && step === 'ask') return null;

  if (step === 'confirm') {
    return (
      <ConfirmDownloadDialog
        onClose={onDismiss}
        onConfirm={() => {
          setStep('progress');
          void h264.download();
        }}
      />
    );
  }

  const state = status?.state ?? 'notInstalled';
  const title = t('openh264.needs.title');

  if (step === 'progress') {
    const pct = progress === null ? null : Math.round(progress * 100);
    const failed = !downloading && error;
    return (
      <Dialog
        title={title}
        onClose={downloading ? undefined : onDismiss}
        footer={
          downloading ? (
            <Button variant="secondary" onClick={h264.cancel}>
              {t('openh264.cancel')}
            </Button>
          ) : (
            <>
              <Button variant="secondary" onClick={onDismiss}>
                {t('openh264.needs.close')}
              </Button>
              {failed && state !== 'unsupported' && (
                <Button variant="primary" className="h-8" onClick={() => setStep('confirm')}>
                  {t('openh264.retry')}
                </Button>
              )}
            </>
          )
        }
      >
        {downloading ? (
          <div className="flex flex-col gap-2">
            <p role="status">
              {pct === null ? t('openh264.state.downloading') : t('openh264.state.downloadingPct', { pct })}
            </p>
            <Bar mode={pct === null ? 'indeterminate' : 'determinate'} pct={pct ?? 0} label={t('openh264.progress')} />
          </div>
        ) : failed ? (
          <p role={error === 'cancelled' ? 'status' : 'alert'} className={error === 'cancelled' ? '' : 'text-danger'}>
            {t(`openh264.errors.${error}`)}
          </p>
        ) : null}
      </Dialog>
    );
  }

  const enable = async () => {
    setEnabling(true);
    const e = await h264.setEnabled(true);
    setEnabling(false);
    if (e) setEnableError(e);
    else onResolved();
  };

  const mode =
    state === 'installed'
      ? status?.enabled
        ? 'ready'
        : 'off'
      : state === 'broken'
        ? 'broken'
        : state === 'unsupported'
          ? 'unsupported'
          : 'download';
  const text = {
    download: t('openh264.needs.text'),
    off: t('openh264.needs.offText'),
    broken: t('openh264.needs.brokenText'),
    ready: t('openh264.needs.readyText'),
    unsupported: t('openh264.needs.unsupportedText'),
  }[mode];

  return (
    <Dialog
      title={title}
      onClose={onDismiss}
      describedBy={body}
      footer={
        <>
          <Button variant="ghost" onClick={onDismiss}>
            {t('openh264.needs.cancel')}
          </Button>
          <Button variant="secondary" onClick={onDismiss}>
            {t('openh264.needs.other')}
          </Button>
          {(mode === 'download' || mode === 'broken') && (
            <Button variant="primary" className="h-8" onClick={() => setStep('confirm')}>
              {mode === 'broken' ? t('openh264.downloadAgain') : t('openh264.needs.download')}
            </Button>
          )}
          {mode === 'off' && (
            <Button variant="primary" className="h-8" disabled={enabling} onClick={() => void enable()}>
              {t('openh264.needs.turnOn')}
            </Button>
          )}
          {mode === 'ready' && (
            <Button variant="primary" className="h-8" onClick={onResolved}>
              {t('openh264.needs.again')}
            </Button>
          )}
        </>
      }
    >
      <p id={body}>{text}</p>
      {enableError && (
        <p role="alert" className="mt-3 text-danger">
          {t(`openh264.errors.${enableError}`)}
        </p>
      )}
    </Dialog>
  );
}
