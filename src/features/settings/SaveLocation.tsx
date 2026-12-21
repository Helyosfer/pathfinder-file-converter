import { useTranslation } from 'react-i18next';
import { api, type Settings } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dropdown, MenuItem } from '../../ui/Dropdown';
import { CheckIcon, ChevronIcon, FolderIcon } from '../../ui/icons';
import { activeProfile, resolveOutDir, shortPath } from './settings';

/** Alt çubuktaki "Kayıt yeri: … ▾": geçerli kayıt yeri ve hızlı değiştirme. */
export function SaveLocation({ settings, onChange }: { settings: Settings; onChange: (dir: string | null) => void }) {
  const { t } = useTranslation();
  const dir = resolveOutDir(settings);
  const profile = activeProfile(settings);
  const fromProfile = !!profile?.outputDir;

  const choose = async () => {
    const picked = await api.pickFolder();
    if (picked) onChange(picked);
  };

  return (
    <div className="flex min-w-0 items-center gap-1 text-xs">
      <span className="shrink-0 text-text-3">{t('output.label')}</span>
      <Dropdown
        label={t('output.label')}
        align="start"
        className="min-w-64"
        trigger={(p) => (
          <Button
            ref={p.ref}
            variant="ghost"
            aria-expanded={p.open}
            aria-haspopup="menu"
            onClick={p.toggle}
            title={dir ?? undefined}
            className={`h-7 min-w-0 px-2 text-xs ${p.open ? 'bg-raised text-text' : ''}`}
          >
            <FolderIcon className="shrink-0" />
            <span className="truncate">{dir ? shortPath(dir) : t('output.source')}</span>
            {fromProfile && <span className="shrink-0 text-text-3">({profile!.name})</span>}
            <ChevronIcon className={`shrink-0 transition-transform ${p.open ? 'rotate-180' : ''}`} />
          </Button>
        )}
      >
        {(close) => (
          <>
            {fromProfile && (
              <p className="px-2.5 pt-1 pb-2 text-xs leading-snug text-text-3">
                {t('output.profileNote', { name: profile!.name })}
              </p>
            )}
            <MenuItem selected={!settings.outputDir} onClick={() => (onChange(null), close())}>
              <CheckIcon className={settings.outputDir ? 'invisible' : 'text-accent-ink'} />
              {t('output.source')}
            </MenuItem>
            {settings.outputDir && (
              <MenuItem selected onClick={close}>
                <CheckIcon className="text-accent-ink" />
                <span className="truncate" title={settings.outputDir}>
                  {shortPath(settings.outputDir)}
                </span>
              </MenuItem>
            )}
            <div className="my-1 h-px bg-line" />
            <MenuItem onClick={() => (close(), void choose())}>
              <FolderIcon />
              {t('output.choose')}
            </MenuItem>
          </>
        )}
      </Dropdown>
    </div>
  );
}
