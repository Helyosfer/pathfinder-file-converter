import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type Openh264Error } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dialog } from '../../ui/Dialog';
import { DOWNLOAD_BYTES } from './openh264';

/** "0,6 MB" / "0.6 MB": doğrulanmış indirme boyutu, bir ondalıkla. */
function downloadSize(lang: string) {
  return `${new Intl.NumberFormat(lang, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(DOWNLOAD_BYTES / 1e6)} MB`;
}

/**
 * İndirme onayı. Yalnızca "İndir" `onConfirm`'u çağırır; Vazgeç, Escape ve dış tıklama hiçbir şey
 * başlatmadan kapatır. Odak "Vazgeç"te başlar (Enter indirmeyi başlatmaz).
 */
export function ConfirmDownloadDialog({ onConfirm, onClose }: { onConfirm: () => void; onClose: () => void }) {
  const { t, i18n } = useTranslation();
  const body = useId();
  return (
    <Dialog
      title={t('openh264.confirm.title')}
      onClose={onClose}
      describedBy={body}
      footer={
        <>
          <Button variant="secondary" data-autofocus onClick={onClose}>
            {t('openh264.confirm.cancel')}
          </Button>
          <Button variant="primary" className="h-8" onClick={onConfirm}>
            {t('openh264.confirm.go')}
          </Button>
        </>
      }
    >
      <ul id={body} className="flex list-disc flex-col gap-1.5 pl-4">
        <li>{t('openh264.confirm.source')}</li>
        <li>{t('openh264.confirm.private')}</li>
        <li>{t('openh264.confirm.ip')}</li>
        <li>{t('openh264.confirm.size', { size: downloadSize(i18n.language) })}</li>
        <li>{t('openh264.confirm.offline')}</li>
      </ul>
    </Dialog>
  );
}

/** Cisco BINARY_LICENSE metninin tamamı (uygulamaya gömülü; ağa çıkılmaz). */
export function LicenseDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let gone = false;
    api.openh264License().then(
      (s) => !gone && setText(s),
      () => !gone && setFailed(true),
    );
    return () => {
      gone = true;
    };
  }, []);
  return (
    <Dialog
      wide
      title={t('openh264.licenseDialog.title')}
      onClose={onClose}
      footer={
        <Button variant="secondary" onClick={onClose}>
          {t('openh264.licenseDialog.close')}
        </Button>
      }
    >
      {text !== null ? (
        // Kaydırılabilir alan klavyeyle de kaydırılabilsin diye odaklanabilir.
        <pre
          tabIndex={0}
          aria-label={t('openh264.licenseDialog.title')}
          className="max-h-[60vh] overflow-auto rounded-lg border border-line bg-bg p-3 font-mono text-[11.5px] leading-relaxed whitespace-pre-wrap text-text-2 outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
        >
          {text}
        </pre>
      ) : failed ? (
        <p role="alert" className="text-danger">
          {t('openh264.licenseDialog.failed')}
        </p>
      ) : (
        <p role="status">{t('openh264.licenseDialog.loading')}</p>
      )}
    </Dialog>
  );
}

/** Kaldırma onayı; yalnızca indirilen bileşen silinir. Hata olursa pencere açık kalır. */
export function RemoveDialog({
  onRemove,
  onClose,
}: {
  onRemove: () => Promise<Openh264Error | null>;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [error, setError] = useState<Openh264Error | null>(null);
  const [working, setWorking] = useState(false);
  const body = useId();
  const go = async () => {
    setWorking(true);
    setError(null);
    const e = await onRemove();
    setWorking(false);
    if (e) setError(e);
    else onClose();
  };
  return (
    <Dialog
      title={t('openh264.removeDialog.title')}
      onClose={onClose}
      describedBy={body}
      footer={
        <>
          <Button variant="secondary" data-autofocus onClick={onClose}>
            {t('openh264.removeDialog.cancel')}
          </Button>
          <Button variant="primary" className="h-8" disabled={working} onClick={() => void go()}>
            {t('openh264.removeDialog.go')}
          </Button>
        </>
      }
    >
      <p id={body}>{t('openh264.removeDialog.text')}</p>
      {error && (
        <p role="alert" className="mt-3 text-danger">
          {t(`openh264.errors.${error}`)}
        </p>
      )}
    </Dialog>
  );
}
