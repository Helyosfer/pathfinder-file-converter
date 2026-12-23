import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import i18n from '../../i18n';
import { api, type Lang, type Settings, type SystemScan } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { ChipIcon, ShieldIcon } from '../../ui/icons';
import { Logo } from '../../ui/Logo';
import { Segmented } from '../../ui/Segmented';
import { ScanSummary } from './ScanSummary';
import { compressSecondsFor, jobsFor, systemLanguage } from './settings';

type Level = Exclude<Settings['perf']['level'], 'custom'>;

/**
 * İlk açılış: dil seçimi, ardından "Bilgisayarınızı tarayalım mı?". Atlanırsa düşük düzey; taranırsa
 * önerilen düzey seçili gelir, kişi onaylar.
 */
export function FirstRun({ settings, onDone }: { settings: Settings; onDone: (s: Settings) => void }) {
  const { t } = useTranslation();
  const [step, setStep] = useState<'language' | 'scan'>(settings.language ? 'scan' : 'language');
  const [lang, setLang] = useState<Lang>(settings.language ?? systemLanguage(navigator.language));
  const [scanning, setScanning] = useState(false);
  const [saving, setSaving] = useState(false);
  const [scan, setScan] = useState<SystemScan | null>(null);
  const [level, setLevel] = useState<Level>('low');
  const [failed, setFailed] = useState(false);

  const pickLang = (l: Lang) => {
    setLang(l);
    void i18n.changeLanguage(l);
  };

  const finish = (lv: Level, cores: number) => {
    setSaving(true);
    onDone({
      ...settings,
      language: lang,
      benchMs: scan?.benchMs ?? settings.benchMs,
      perf: { level: lv, configured: true, jobs: jobsFor(lv, cores), compressSeconds: compressSecondsFor(lv) },
    });
  };

  const runScan = async () => {
    setScanning(true);
    setFailed(false);
    try {
      const s = await api.scanSystem();
      setScan(s);
      setLevel(s.recommended);
    } catch {
      setFailed(true);
    } finally {
      setScanning(false);
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center overflow-y-auto bg-bg p-6">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="first-run-title"
        className="w-full max-w-md rounded-2xl border border-line bg-panel p-7 shadow-2xl shadow-black/40"
      >
        <div className="mb-6 flex items-center gap-3">
          <Logo size={40} />
          <div>
            <h1 id="first-run-title" className="text-lg font-semibold">
              {t('firstRun.welcome')}
            </h1>
            <p className="text-[13px] text-text-3">{t('firstRun.tagline')}</p>
          </div>
        </div>

        {step === 'language' ? (
          <>
            <h2 className="mb-2 text-sm font-medium text-text-2">{t('firstRun.language')}</h2>
            <Segmented<Lang>
              label={t('firstRun.language')}
              value={lang}
              className="w-full"
              options={[
                { value: 'tr', label: 'Türkçe' },
                { value: 'en', label: 'English' },
              ]}
              onChange={pickLang}
            />
            <div className="mt-7 flex justify-end">
              <Button variant="primary" onClick={() => setStep('scan')}>
                {t('firstRun.continue')}
              </Button>
            </div>
          </>
        ) : !scan ? (
          <>
            <div className="flex gap-3">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-accent/12 text-lg text-accent-ink">
                <ChipIcon />
              </div>
              <div>
                <h2 className="text-[15px] font-semibold">{t('firstRun.scanTitle')}</h2>
                <p className="mt-1 text-[13px] leading-relaxed text-text-2">{t('firstRun.scanText')}</p>
              </div>
            </div>
            <p className="mt-4 flex items-center gap-2 text-xs text-text-3">
              <ShieldIcon className="shrink-0" />
              {t('firstRun.scanPrivate')}
            </p>
            {failed && (
              <p role="alert" className="mt-3 text-xs text-danger">
                {t('firstRun.scanFailed')}
              </p>
            )}
            <div className="mt-7 flex items-center justify-end gap-2">
              <Button variant="ghost" disabled={scanning || saving} onClick={() => finish('low', 1)}>
                {t('firstRun.skip')}
              </Button>
              <Button variant="primary" disabled={scanning || saving} onClick={() => void runScan()}>
                {scanning ? t('firstRun.scanning') : t('firstRun.scan')}
              </Button>
            </div>
          </>
        ) : (
          <>
            <h2 className="text-[15px] font-semibold">{t('firstRun.resultTitle')}</h2>
            <ScanSummary scan={scan} className="mt-3" />
            <h3 className="mt-5 mb-2 text-sm font-medium text-text-2">{t('settings.perf.title')}</h3>
            <Segmented<Level>
              label={t('settings.perf.title')}
              value={level}
              className="w-full"
              options={(['low', 'medium', 'high'] as Level[]).map((l) => ({
                value: l,
                label: l === scan.recommended ? `${t(`settings.perf.${l}`)} ★` : t(`settings.perf.${l}`),
              }))}
              onChange={setLevel}
            />
            <p className="mt-2 text-xs text-text-3">
              {t(`settings.perf.${level}Hint`)} · {t('settings.perf.jobs', { count: jobsFor(level, scan.cores) })}
            </p>
            <div className="mt-7 flex justify-end">
              <Button variant="primary" disabled={saving} onClick={() => finish(level, scan.cores)}>
                {t('firstRun.confirm')}
              </Button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
