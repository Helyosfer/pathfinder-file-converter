import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type Format, type GpuStatus, type HwVideo, type Kind, type Lang, type Profile, type Settings, type SystemScan } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { CloseIcon, FolderIcon, PlusIcon, RefreshIcon, TrashIcon } from '../../ui/icons';
import { Segmented, Switch } from '../../ui/Segmented';
import { LicenseDialog } from '../components/Openh264Dialogs';
import { Openh264Settings } from '../components/Openh264Settings';
import type { Openh264 } from '../components/openh264';
import { isWindows } from '../../lib/platform';
import { formatSize, MB, parseMb } from '../convert/format';
import { incompatibleImageTarget } from '../convert/store';
import { LookPicker } from './LookPicker';
import { ScanSummary } from './ScanSummary';
import { compressSecondsFor, formatLabel, jobsFor, KINDS, newProfile, PROFILE_TARGETS, shortPath } from './settings';

type Level = 'low' | 'medium' | 'high';

/** Pencere içi ayarlar paneli (sağdan açılır). Her değişiklik hemen kaydedilir. */
export function SettingsPanel({
  settings,
  save,
  saveAlert,
  h264,
  onClose,
  focusProfiles = false,
}: {
  settings: Settings;
  save: (f: (s: Settings) => Settings) => void;
  saveAlert: ReactNode;
  /** İsteğe bağlı OpenH264 bileşeni (uygulama düzeyinde paylaşılır). */
  h264: Openh264;
  onClose: () => void;
  /** "Profilleri yönet"ten açıldıysa profiller bölümüne kaydırılır. */
  focusProfiles?: boolean;
}) {
  const { t } = useTranslation();
  const [scan, setScan] = useState<SystemScan | null>(null);
  const [scanning, setScanning] = useState(false);
  const panel = useRef<HTMLDivElement>(null);
  const profilesRef = useRef<HTMLElement>(null);
  const cores = Math.max(1, scan?.cores ?? navigator.hardwareConcurrency ?? 4);

  useEffect(() => {
    if (focusProfiles) profilesRef.current?.scrollIntoView({ block: 'start' });
    panel.current?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose, focusProfiles]);

  const [gpu, setGpu] = useState<GpuStatus | null>(null);
  const [version, setVersion] = useState<string | null>(null);
  const [ciscoLicense, setCiscoLicense] = useState(false);
  const refreshH264 = h264.refresh;
  // Bileşen durumu: ağa çıkmaz. İndirme asla burada başlamaz.
  useEffect(() => void refreshH264(), [refreshH264]);
  useEffect(() => {
    let disposed = false;
    api.gpuStatus().then(
      (status) => { if (!disposed) setGpu(status); },
      () => { if (!disposed) setGpu({ available: false }); },
    );
    api.appVersion().then(
      (v) => { if (!disposed) setVersion(v); },
      () => {},
    );
    return () => { disposed = true; };
  }, []);

  const gpuName = [gpu?.name, gpu?.api && (gpu.api === 'vulkan' ? 'Vulkan' : gpu.api.toUpperCase())]
    .filter(Boolean);
  const setLevel = (level: Level, c = cores, benchMs?: number) =>
    save((s) => ({
      ...s,
      benchMs: benchMs ?? s.benchMs,
      perf: { level, configured: true, jobs: jobsFor(level, c), compressSeconds: compressSecondsFor(level) },
    }));

  const rescan = async () => {
    setScanning(true);
    try {
      const r = await api.scanSystem();
      setScan(r);
      setLevel(r.recommended, r.cores, r.benchMs);
    } catch {
      // Tarama başarısızsa düzey değişmez.
    } finally {
      setScanning(false);
    }
  };

  const pickOut = async () => {
    const dir = await api.pickFolder();
    if (dir) save((s) => ({ ...s, outputDir: dir }));
  };

  const setProfile = (id: string, f: (p: Profile) => Profile) =>
    save((s) => ({ ...s, profiles: s.profiles.map((p) => (p.id === id ? f(p) : p)) }));

  const addProfile = () =>
    save((s) => ({ ...s, profiles: [...s.profiles, newProfile(t('profile.newName', { n: s.profiles.length + 1 }))] }));

  const removeProfile = (id: string) =>
    save((s) => ({
      ...s,
      profiles: s.profiles.filter((p) => p.id !== id),
      activeProfile: s.activeProfile === id ? null : s.activeProfile,
    }));

  const level = settings.perf.level;

  return (
    <div className="fixed inset-0 z-40 flex justify-end bg-black/50" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        className="flex h-full w-full max-w-[460px] flex-col border-l border-line-2 bg-panel shadow-2xl shadow-black/50"
      >
        <header className="flex h-14 shrink-0 items-center gap-2 border-b border-line px-5">
          <h2 id="settings-title" className="text-[15px] font-semibold">
            {t('settings.title')}
          </h2>
          <Button variant="icon" className="ml-auto" aria-label={t('settings.close')} title={t('settings.close')} onClick={onClose}>
            <CloseIcon />
          </Button>
        </header>
        {saveAlert}

        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-5">
          <Group title={t('settings.language')}>
            <Segmented<Lang>
              label={t('settings.language')}
              value={settings.language}
              options={[
                { value: 'tr', label: 'Türkçe' },
                { value: 'en', label: 'English' },
              ]}
              onChange={(language) => save((s) => ({ ...s, language }))}
            />
          </Group>

          <Group title={t('settings.look.title')}>
            <LookPicker value={settings.look} onChange={(look) => save((s) => ({ ...s, look }))} />
          </Group>

          <Group
            title={t('tabs.show')}
            action={
              <Switch
                label={t('tabs.show')}
                checked={!settings.hideCategoryTabs}
                onChange={(visible) => save((s) => ({ ...s, hideCategoryTabs: !visible }))}
              />
            }
          >
            <p className="text-xs text-text-3">{t('tabs.hint')}</p>
          </Group>

          <Group
            title={t('tabs.previews')}
            action={
              <Switch
                label={t('tabs.previews')}
                checked={settings.thumbnails}
                onChange={(visible) => save((s) => ({ ...s, thumbnails: visible }))}
              />
            }
          >
            <p className="text-xs text-text-3">{t('tabs.previewHint')}</p>
          </Group>

          <Group title={t('settings.output.title')}>
            <Segmented<'source' | 'folder'>
              label={t('settings.output.title')}
              value={settings.outputDir ? 'folder' : 'source'}
              options={[
                { value: 'source', label: t('output.source') },
                { value: 'folder', label: t('settings.output.folder') },
              ]}
              onChange={(v) => (v === 'source' ? save((s) => ({ ...s, outputDir: null })) : void pickOut())}
            />
            {settings.outputDir && (
              <div className="mt-2 flex items-center gap-2 rounded-lg border border-line bg-bg px-3 py-2">
                <FolderIcon className="shrink-0 text-text-3" />
                <span className="min-w-0 flex-1 truncate text-[13px] text-text-2" title={settings.outputDir}>
                  {settings.outputDir}
                </span>
                <Button variant="ghost" className="h-7 text-xs" onClick={() => void pickOut()}>
                  {t('settings.output.change')}
                </Button>
              </div>
            )}
          </Group>

          <Group title={t('settings.perf.title')} hint={t('settings.perf.hint')}>
            <Segmented<Level>
              label={t('settings.perf.title')}
              value={level === 'custom' ? null : level}
              options={(['low', 'medium', 'high'] as Level[]).map((l) => ({ value: l, label: t(`settings.perf.${l}`) }))}
              onChange={(l) => setLevel(l)}
            />
            <p className="mt-2 text-xs text-text-3">
              {level === 'custom' ? t('settings.perf.customHint') : t(`settings.perf.${level}Hint`)} ·{' '}
              {t('settings.perf.jobs', { count: settings.perf.jobs })}
            </p>
            <Button variant="secondary" className="mt-3" disabled={scanning} onClick={() => void rescan()}>
              <RefreshIcon className={scanning ? 'animate-spin' : ''} />
              {scanning ? t('firstRun.scanning') : t('settings.perf.rescan')}
            </Button>
            {scan && <ScanSummary scan={scan} className="mt-3" />}
            <h4 className="mt-4 mb-2 text-[13px] font-medium">{t('settings.gpu.title')}</h4>
            <Segmented<HwVideo>
              label={t('settings.gpu.title')}
              value={settings.hwVideo}
              options={(['auto', 'on', 'off'] as const).map((v) => ({ value: v, label: t(`settings.gpu.${v}`) }))}
              onChange={(hwVideo) => save((s) => ({ ...s, hwVideo }))}
            />
            <p role="status" className="mt-2 text-xs break-words text-text-2">
              {!gpu ? t('settings.gpu.checking') : gpu.busy ? t('settings.gpu.busy') : !gpu.available ? t('settings.gpu.missing') :
                t('settings.gpu.available', { name: gpuName.length === 2 ? `${gpuName[0]} (${gpuName[1]})` : gpuName[0] || 'GPU' })}
            </p>
            <p className="mt-1 text-xs leading-relaxed text-text-3">{t(isWindows() ? 'settings.gpu.hintWindows' : 'settings.gpu.hint')}</p>
          </Group>

          <Group
            title={t('settings.advanced.title')}
            action={
              <Switch
                label={t('settings.advanced.title')}
                checked={settings.advanced}
                onChange={(advanced) => save((s) => ({ ...s, advanced }))}
              />
            }
          >
            {settings.advanced ? (
              <div className="flex flex-col gap-4">
                <label className="flex flex-col gap-1.5">
                  <span className="flex text-[13px] text-text-2">
                    {t('settings.advanced.jobs')}
                    <span className="ml-auto font-semibold text-text tabular-nums">{settings.perf.jobs}</span>
                  </span>
                  <input
                    type="range"
                    min={1}
                    max={cores}
                    value={Math.min(settings.perf.jobs, cores)}
                    onChange={(e) =>
                      save((s) => ({ ...s, perf: { ...s.perf, level: 'custom', configured: true, jobs: Number(e.target.value) } }))
                    }
                    className="accent-accent"
                  />
                  <span className="text-xs text-text-3">{t('settings.advanced.jobsHint', { count: cores })}</span>
                </label>
                <NumberField
                  label={t('settings.advanced.seconds')}
                  hint={t('settings.advanced.secondsHint')}
                  value={settings.perf.compressSeconds}
                  min={1}
                  max={300}
                  onCommit={(compressSeconds) =>
                    save((s) => ({ ...s, perf: { ...s.perf, level: 'custom', configured: true, compressSeconds } }))
                  }
                />
                <div className="flex items-start gap-3">
                  <div className="flex flex-col gap-1">
                    <span className="text-[13px] text-text-2">{t('settings.advanced.keepMetadata')}</span>
                    <span className="text-xs leading-relaxed text-text-3">{t('settings.advanced.keepMetadataHint')}</span>
                  </div>
                  <span className="ml-auto pt-0.5">
                    <Switch
                      label={t('settings.advanced.keepMetadata')}
                      checked={settings.keepMetadata}
                      onChange={(keepMetadata) => save((s) => ({ ...s, keepMetadata }))}
                    />
                  </span>
                </div>
              </div>
            ) : (
              <p className="text-xs text-text-3">{t('settings.advanced.off')}</p>
            )}
          </Group>

          {!isWindows() && (
            <section aria-labelledby="components-title" className="mb-6 border-b border-line pb-6">
              <h3 id="components-title" className="mb-2.5 text-[13px] font-semibold tracking-wide text-text">
                {t('components.title')}
              </h3>
              <Openh264Settings h264={h264} />
            </section>
          )}

          <section ref={profilesRef} className="pt-1">
            <div className="mb-1 flex items-center">
              <h3 className="text-[13px] font-semibold tracking-wide text-text">{t('settings.profiles.title')}</h3>
              <Button variant="ghost" className="ml-auto h-7 text-xs" onClick={addProfile}>
                <PlusIcon />
                {t('settings.profiles.add')}
              </Button>
            </div>
            <p className="mb-3 text-xs leading-relaxed text-text-3">{t('settings.profiles.hint')}</p>
            <div className="flex flex-col gap-3">
              {settings.profiles.map((p) => (
                <ProfileEditor
                  key={p.id}
                  profile={p}
                  onChange={(f) => setProfile(p.id, f)}
                  onDelete={() => removeProfile(p.id)}
                />
              ))}
              {settings.profiles.length === 0 && (
                <p className="rounded-lg border border-dashed border-line-2 px-3 py-4 text-center text-xs text-text-3">
                  {t('settings.profiles.empty')}
                </p>
              )}
            </div>
          </section>

          <section className="mt-6 border-t border-line pt-6">
            <div className="mb-2.5 flex items-baseline justify-between gap-2">
              <h3 className="text-[13px] font-semibold tracking-wide text-text">{t('settings.about.title')}</h3>
              {version && <span className="text-xs text-text-3 tabular-nums">v{version}</span>}
            </div>
            <p className="mb-3 text-xs leading-relaxed text-text-3">{t('settings.about.offlineNote')}</p>
            <div className="flex flex-wrap gap-2">
              <Button variant="ghost" className="h-8 text-xs" onClick={() => void api.openSupportLink('releases')}>
                {t('settings.about.checkUpdates')}
              </Button>
              <Button variant="ghost" className="h-8 text-xs" onClick={() => void api.openSupportLink('issues')}>
                {t('settings.about.feedback')}
              </Button>
              <Button variant="ghost" className="h-8 text-xs" onClick={() => void api.openSupportLink('licenses')}>
                {t('settings.about.licenses')}
              </Button>
              {!isWindows() && (
                <Button variant="ghost" className="h-8 text-xs" onClick={() => setCiscoLicense(true)}>
                  {t('settings.about.openh264License')}
                </Button>
              )}
            </div>
            {ciscoLicense && <LicenseDialog onClose={() => setCiscoLicense(false)} />}
          </section>
        </div>
      </div>
    </div>
  );
}

function Group({ title, hint, action, children }: { title: string; hint?: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="mb-6 border-b border-line pb-6">
      <div className="mb-2.5 flex items-center gap-3">
        <div>
          <h3 className="text-[13px] font-semibold tracking-wide text-text">{title}</h3>
          {hint && <p className="mt-0.5 text-xs leading-relaxed text-text-3">{hint}</p>}
        </div>
        {action && <div className="ml-auto">{action}</div>}
      </div>
      {children}
    </section>
  );
}

const inputCls =
  'h-8 rounded-md border border-line-2 bg-bg px-2.5 text-[13px] text-text outline-none placeholder:text-text-3 focus:border-accent';

function NumberField({
  label,
  hint,
  value,
  min,
  max,
  onCommit,
}: {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  onCommit: (v: number) => void;
}) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const v = Math.round(Number(text));
    if (!Number.isFinite(v) || text.trim() === '') return setText(String(value));
    const c = Math.min(max, Math.max(min, v));
    setText(String(c));
    if (c !== value) onCommit(c);
  };
  return (
    <label className="flex flex-col gap-1.5">
      <span className="text-[13px] text-text-2">{label}</span>
      <input
        value={text}
        inputMode="numeric"
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === 'Enter' && commit()}
        className={`${inputCls} w-24 tabular-nums`}
      />
      {hint && <span className="text-xs text-text-3">{hint}</span>}
    </label>
  );
}

function ProfileEditor({
  profile,
  onChange,
  onDelete,
}: {
  profile: Profile;
  onChange: (f: (p: Profile) => Profile) => void;
  onDelete: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [name, setName] = useState(profile.name);
  const [draftMb, setDraftMb] = useState<string | null>(null);
  // 1 bayt = 0,000001 MB. Gruplama ayracı ondalık ayracıyla karışabilir.
  const mb = draftMb ?? (profile.maxBytes === null
    ? ''
    : new Intl.NumberFormat(i18n.language, { useGrouping: false, maximumFractionDigits: 6 }).format(profile.maxBytes / MB));
  const [badMb, setBadMb] = useState(false);
  const incompatible = incompatibleImageTarget(profile);
  useEffect(() => setName(profile.name), [profile.name]);

  const commitName = () => {
    const n = name.trim();
    if (!n) return setName(profile.name);
    if (n !== profile.name) onChange((p) => ({ ...p, name: n }));
  };
  const commitMb = () => {
    if (draftMb === null) return;
    const empty = draftMb.trim() === '';
    const maxBytes = empty ? null : parseMb(draftMb);
    if (!empty && maxBytes === null) return setBadMb(true);
    setDraftMb(null);
    if (maxBytes !== profile.maxBytes) onChange((p) => ({ ...p, maxBytes }));
  };
  const setTarget = (kind: Kind, f: Format | '') =>
    onChange((p) => {
      const targets = { ...p.targets };
      if (f) targets[kind] = f;
      else delete targets[kind];
      return { ...p, targets };
    });
  const pickDir = async () => {
    const dir = await api.pickFolder();
    if (dir) onChange((p) => ({ ...p, outputDir: dir }));
  };

  return (
    <div className="rounded-xl border border-line bg-bg/60 p-3.5" aria-label={profile.name} role="group">
      <div className="flex items-center gap-2">
        <input
          value={name}
          aria-label={t('settings.profiles.name')}
          onChange={(e) => setName(e.target.value)}
          onBlur={commitName}
          onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
          className={`${inputCls} min-w-0 flex-1 font-medium`}
        />
        <Button
          variant="icon"
          aria-label={t('settings.profiles.delete', { name: profile.name })}
          title={t('settings.profiles.delete', { name: profile.name })}
          className="hover:text-danger"
          onClick={onDelete}
        >
          <TrashIcon />
        </Button>
      </div>
      <div className="mt-3 grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-2">
        {KINDS.map((k) => (
          <label key={k} className="contents">
            <span className="text-xs text-text-2">{t(`kinds.${k}`)}</span>
            <select
              value={profile.targets[k] ?? ''}
              onChange={(e) => setTarget(k, e.target.value as Format | '')}
              className={`${inputCls} cursor-pointer`}
            >
              <option value="">{t('settings.profiles.noTarget')}</option>
              {PROFILE_TARGETS[k].map((f) => (
                <option key={f} value={f}>
                  {formatLabel(f)}
                </option>
              ))}
            </select>
          </label>
        ))}
        <label className="contents">
          <span className="text-xs text-text-2">{t('settings.profiles.maxSize')}</span>
          <span className="relative">
            <input
              value={mb}
              inputMode="decimal"
              placeholder={t('settings.profiles.noLimit')}
              aria-invalid={badMb}
              onChange={(e) => {
                setDraftMb(e.target.value);
                setBadMb(false);
              }}
              onBlur={commitMb}
              onKeyDown={(e) => e.key === 'Enter' && commitMb()}
              className={`${inputCls} w-full pr-9 ${badMb ? 'border-danger' : ''}`}
            />
            <span className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-xs text-text-3">MB</span>
          </span>
        </label>
        {badMb && (
          <p role="alert" className="col-start-2 text-xs text-danger">
            {t('settings.profiles.badSize')}
          </p>
        )}
        {incompatible && (
          <p role="alert" className="col-start-2 text-xs text-danger">
            {t('settings.profiles.incompatibleTarget', { format: formatLabel(incompatible) })}
          </p>
        )}
        {profile.maxBytes && !badMb && !incompatible && (
          <p className="col-start-2 text-xs text-text-3">
            {t('settings.profiles.maxSizeHint', { limit: formatSize(profile.maxBytes, i18n.language) })}
          </p>
        )}
        <span className="text-xs text-text-2">{t('settings.profiles.output')}</span>
        <div className="flex min-w-0 items-center gap-1.5">
          <span className="min-w-0 flex-1 truncate text-xs text-text-3" title={profile.outputDir ?? undefined}>
            {profile.outputDir ? shortPath(profile.outputDir) : t('settings.profiles.outputDefault')}
          </span>
          <Button variant="ghost" className="h-7 text-xs" onClick={() => void pickDir()}>
            {t('settings.profiles.chooseFolder')}
          </Button>
          {profile.outputDir && (
            <Button variant="ghost" className="h-7 text-xs" onClick={() => onChange((p) => ({ ...p, outputDir: null }))}>
              {t('settings.profiles.clearFolder')}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
