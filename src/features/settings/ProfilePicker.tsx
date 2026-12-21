import { useTranslation } from 'react-i18next';
import type { Settings } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dropdown, MenuItem } from '../../ui/Dropdown';
import { CheckIcon, ChevronIcon, GearIcon, LayersIcon } from '../../ui/icons';
import { activeProfile } from './settings';

/** Üst çubuktaki profil seçici: "Profil: Yok ▾". */
export function ProfilePicker({
  settings,
  onSelect,
  onManage,
}: {
  settings: Settings;
  onSelect: (id: string | null) => void;
  onManage: () => void;
}) {
  const { t } = useTranslation();
  const active = activeProfile(settings);
  return (
    <Dropdown
      label={t('profile.menu')}
      className="min-w-56"
      trigger={(p) => (
        <Button
          ref={p.ref}
          variant="ghost"
          aria-expanded={p.open}
          aria-haspopup="menu"
          onClick={p.toggle}
          className={`max-w-64 ${p.open ? 'bg-raised text-text' : ''}`}
        >
          <LayersIcon className={active ? 'text-accent-ink' : ''} />
          <span className="text-text-3">{t('profile.label')}</span>
          <span className={`truncate ${active ? 'font-medium text-text' : ''}`}>{active?.name ?? t('profile.none')}</span>
          <ChevronIcon className={`shrink-0 transition-transform ${p.open ? 'rotate-180' : ''}`} />
        </Button>
      )}
    >
      {(close) => (
        <>
          <MenuItem selected={!active} onClick={() => (onSelect(null), close())}>
            <CheckIcon className={active ? 'invisible' : 'text-accent-ink'} />
            {t('profile.none')}
          </MenuItem>
          {settings.profiles.map((pr) => (
            <MenuItem key={pr.id} selected={pr.id === active?.id} onClick={() => (onSelect(pr.id), close())}>
              <CheckIcon className={pr.id === active?.id ? 'text-accent-ink' : 'invisible'} />
              <span className="truncate">{pr.name}</span>
            </MenuItem>
          ))}
          <div className="my-1 h-px bg-line" />
          <MenuItem onClick={() => (close(), onManage())}>
            <GearIcon />
            {t('profile.manage')}
          </MenuItem>
        </>
      )}
    </Dropdown>
  );
}
