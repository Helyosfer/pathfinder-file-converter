import { useCallback, useEffect, useLayoutEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type Look } from './lib/ipc';
import { NeedsH264Dialog } from './features/components/NeedsH264Dialog';
import { useOpenh264 } from './features/components/openh264';
import { useNeedsH264 } from './features/components/useNeedsH264';
import { EbookDialog } from './features/ebook/EbookDialog';
import { useEbook } from './features/ebook/useEbook';
import { Section } from './features/convert/Section';
import { category, inTab, isFinished, profilePlan, sections, tabCounts, type Tab } from './features/convert/store';
import { Tabs } from './features/convert/Tabs';
import { useConverter } from './features/convert/useConverter';
import { usePages } from './features/pages/usePages';
import { FirstRun } from './features/settings/FirstRun';
import { ProfilePicker } from './features/settings/ProfilePicker';
import { SaveLocation } from './features/settings/SaveLocation';
import { SettingsPanel } from './features/settings/SettingsPanel';
import { activeProfile, resolveOutDir } from './features/settings/settings';
import { useSettings } from './features/settings/useSettings';
import { Button } from './ui/Button';
import { GearIcon, PlayIcon, ShieldIcon, UploadIcon } from './ui/icons';
import { Hero } from './ui/Hero';
import { hue } from './ui/kinds';
import { Logo } from './ui/Logo';

export default function App() {
  const { t } = useTranslation();
  const prefs = useSettings();
  const { settings, save } = prefs;
  const conv = useConverter(resolveOutDir(settings), settings.perf.jobs);
  const { addPaths: inspectAndAdd } = conv;
  const [dragging, setDragging] = useState(false);
  const [selected, setTab] = useState<Tab>('all');
  const showTabs = !settings.hideCategoryTabs;
  const tab = showTabs ? selected : 'all';
  const addPaths = useCallback(async (paths: string[]) => {
    const infos = await inspectAndAdd(paths);
    setTab((current) => current !== 'all' && infos.some((info) => category(info) !== current) ? 'all' : current);
  }, [inspectAndAdd]);
  const [panel, setPanel] = useState<null | 'settings' | 'profiles'>(null);
  // İsteğe bağlı H.264 bileşeni: durum yalnızca Ayarlar açılınca ya da `needsH264` gelince sorulur.
  const h264 = useOpenh264();
  const needs = useNeedsH264(conv.items, conv.retry);
  const pages = usePages(conv, dragging, addPaths);
  const { drop } = pages;
  const ebook = useEbook(settings, save, conv);
  const { takeDrop } = ebook;

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void api
      .onDrop((e) => {
        if (e.type === 'over') setDragging(true);
        else if (e.type === 'leave') setDragging(false);
        else {
          setDragging(false);
          if (!takeDrop(e.paths)) void drop(e.paths);
        }
      })
      .then((f) => (gone ? f() : (stop = f)));
    return () => {
      gone = true;
      stop?.();
    };
  }, [drop, takeDrop]);

  // Görünüş bütün pencereye uygulanır (index.css).
  useLayoutEffect(() => {
    document.documentElement.dataset.look = settings.look;
  }, [settings.look]);

  const pick = async () => addPaths(await api.pickFiles(t('drop.allFiles')));
  const counts = useMemo(() => tabCounts(conv.items), [conv.items]);
  const groups = useMemo(() => sections(conv.items, tab), [conv.items, tab]);
  const profile = activeProfile(settings);
  const plan = useMemo(() => (profile ? profilePlan(inTab(conv.items, tab), profile) : []), [conv.items, profile, tab]);
  const hasFinished = inTab(conv.items, tab).some(isFinished);
  const empty = conv.items.length === 0;
  const closePanel = useCallback(() => setPanel(null), []);
  const saveAlert = prefs.saveError && (
    <p role="alert" className="shrink-0 px-4 py-2 text-xs text-danger">
      {t('settings.saveFailed')} {prefs.saveError !== 'write' && `${t(`errors.${prefs.saveError}`)} `}
      {t('settings.previousKept')}
    </p>
  );

  return (
    <div className={`pf-light ${hue(tab)} relative flex h-full flex-col`} inert={!prefs.loaded}>
      <header className="flex h-12 shrink-0 items-center gap-2 px-4">
        <Logo size={24} />
        <h1 className="mr-2 text-[14.5px] font-semibold tracking-wide">Pathfinder</h1>
        <div className="ml-auto flex min-w-0 items-center gap-1.5">
          <ProfilePicker
            settings={settings}
            onSelect={(id) => void save((s) => ({ ...s, activeProfile: id }))}
            onManage={() => setPanel('profiles')}
          />
          {profile && plan.length > 0 && (
            <Button variant="primary" className="h-8 px-3" onClick={() => conv.applyProfile(profile, tab, ebook.optionsFor)}>
              <PlayIcon />
              {t('profile.apply', { count: plan.length })}
            </Button>
          )}
          <div className="mx-1 h-5 w-px bg-line" />
          <Button variant="ghost" onClick={() => setPanel('settings')}>
            <GearIcon />
            {t('settings.title')}
          </Button>
        </div>
      </header>
      {!panel && !prefs.firstRun && saveAlert}

      {(showTabs || hasFinished) && (
        <nav className="pf-nav shrink-0">
          <div className="mx-auto flex max-w-5xl items-center gap-2 px-4">
            {showTabs && <Tabs tab={tab} counts={counts} onSelect={setTab} />}
            {hasFinished && (
              <Button variant="ghost" className="ml-auto h-7 text-xs" onClick={() => conv.clearFinished(tab)}>
                {t('app.clearFinished')}
              </Button>
            )}
          </div>
        </nav>
      )}

      <main
        id="tab-panel"
        role={!showTabs ? undefined : 'tabpanel'}
        aria-labelledby={!showTabs ? undefined : `tab-${tab}`}
        // relative: dar pencerede gizlenen düğme adları (sr-only) listeyle birlikte kaysın, pencereyi uzatmasın.
        className="relative min-h-0 flex-1 overflow-y-auto"
      >
        {empty ? (
          <EmptyState look={settings.look} tab={tab} onPick={() => void pick()} />
        ) : (
          <div className="mx-auto flex max-w-5xl flex-col gap-3.5 px-4 pt-2 pb-4">
            <DropStrip onPick={() => void pick()} />
            {groups.length === 0 ? (
              <p className="py-12 text-center text-sm text-text-3">{t('tabs.empty')}</p>
            ) : (
              groups.map((g) => (
                <Section
                  thumbnails={settings.thumbnails}
                  key={g.kind ?? 'other'}
                  kind={g.kind}
                  items={g.items}
                  highlight={g.kind ? profile?.targets[g.kind] : null}
                  onConvertAll={(kind, target) => conv.convertAll(kind, target, tab, ebook.optionsFor)}
                  onCompressAll={(bytes, kind) => conv.compressAll(bytes, kind, tab)}
                  onConvert={(path, target) => conv.convert(path, target, ebook.optionsFor)}
                  onCompress={conv.compress}
                  onPages={(path) => pages.open([path])}
                  onMerge={pages.open}
                  onRetry={conv.retry}
                  onCancel={conv.cancel}
                  onCancelMany={conv.cancelMany}
                  started={conv.started}
                  onReset={conv.reset}
                  onRemove={conv.remove}
                  onEbook={ebook.open}
                  isEbookSet={ebook.isSet}
                />
              ))
            )}
          </div>
        )}
      </main>

      <footer className="flex h-10 shrink-0 items-center gap-3 border-t border-line bg-bg/45 px-3">
        <SaveLocation settings={settings} onChange={(dir) => void save((s) => ({ ...s, outputDir: dir }))} />
        <p className="ml-auto flex shrink-0 items-center gap-1.5 text-xs text-text-3">
          <ShieldIcon className="shrink-0" />
          {t('app.local')}
        </p>
      </footer>

      {dragging && !pages.view && !ebook.info && (
        <div className="pointer-events-none absolute inset-3 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-accent bg-bg/85">
          <p className="flex items-center gap-3 text-lg font-semibold text-accent-ink">
            <UploadIcon className="text-2xl" />
            {t('drop.overlay')}
          </p>
        </div>
      )}

      {panel && (
        <SettingsPanel
          settings={settings}
          save={save}
          saveAlert={saveAlert}
          h264={h264}
          onClose={closePanel}
          focusProfiles={panel === 'profiles'}
        />
      )}

      {pages.view}
      {ebook.info && <EbookDialog key={ebook.info.path} info={ebook.info} dragging={dragging} {...ebook.dialog} />}

      {needs.open && <NeedsH264Dialog h264={h264} onDismiss={needs.dismiss} onResolved={needs.resolve} />}

      {prefs.loaded && prefs.firstRun && (
        <FirstRun settings={settings} onDone={(s) => void prefs.finishFirstRun(s)} />
      )}
    </div>
  );
}

function DropStrip({ onPick }: { onPick: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="flex h-11 items-center gap-3 rounded-2xl border border-dashed border-line-2 bg-panel/45 px-3.5">
      <UploadIcon className="shrink-0 text-(--k)" />
      <span className="truncate text-[13px] text-text-2">{t('drop.strip')}</span>
      <Button variant="secondary" className="ml-auto h-7 text-xs" onClick={onPick}>
        {t('drop.choose')}
      </Button>
    </div>
  );
}

function EmptyState({ look, tab, onPick }: { look: Look; tab: Tab; onPick: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-full items-center justify-center p-6 [@media(max-height:560px)]:py-2">
      <div className="pf-drop flex w-full max-w-xl flex-col items-center text-center">
        <Hero look={look} kind={tab} />
        <h2 className="mt-5 text-[22px] [@media(max-height:560px)]:mt-3 [@media(max-height:560px)]:text-lg font-semibold">{tab === 'all' ? t('drop.title') : t('tabs.drop', { category: t(`tabs.${tab}`) })}</h2>
        <p className="mt-2 max-w-md text-[13px] leading-relaxed text-text-2">{tab === 'all' ? t('drop.subtitle') : t('tabs.empty')}</p>
        <Button variant="primary" className="mt-5 [@media(max-height:560px)]:mt-3" onClick={onPick}>
          {t('drop.choose')}
        </Button>
        <p className="mt-6 [@media(max-height:560px)]:mt-3 flex items-center gap-2 text-xs text-text-3">
          <ShieldIcon className="shrink-0" />
          {t('app.privacy')}
        </p>
      </div>
    </div>
  );
}
