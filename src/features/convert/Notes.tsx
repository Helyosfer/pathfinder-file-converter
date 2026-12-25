import { useTranslation } from 'react-i18next';
import { Button } from '../../ui/Button';
import { Dropdown } from '../../ui/Dropdown';
import { AlertIcon } from '../../ui/icons';

/**
 * Sonuçta olmayan ya da farklı görünen şeyler. Satırda sığdığı kadarı (dar pencerede yalnız sayısı)
 * görünür; basınca listenin bütünü açılır.
 */
export function Notes({ notes, hint }: { notes: string[]; hint: string }) {
  const { t } = useTranslation();
  const names = notes.map((n) => t(`row.note.${n}`));
  const text = t('row.notes', { list: names.join(', ') });
  return (
    <Dropdown
      kind="dialog"
      label={t('row.notesTitle')}
      className="w-72 max-w-[calc(100vw-16px)]"
      trigger={({ toggle, open, ...rest }) => (
        <Button
          variant="ghost"
          className={`h-7 min-w-0 shrink! gap-1 px-1.5 text-[11px] text-text! ${open ? 'bg-raised' : ''}`}
          aria-label={text}
          title={`${text}\n${hint}`}
          onClick={toggle}
          {...rest}
        >
          <AlertIcon className="shrink-0 text-xs text-(--color-k-doc)" />
          <span className="truncate max-sm:hidden">{text}</span>
          <span className="tabular-nums sm:hidden">{names.length}</span>
        </Button>
      )}
    >
      {() => (
        <div tabIndex={-1} className="flex max-h-60 flex-col gap-1.5 overflow-y-auto px-1.5 py-1 text-xs outline-none">
          <h3 className="font-semibold text-text">{t('row.notesTitle')}</h3>
          <ul className="list-disc pl-4 text-text">
            {names.map((n) => (
              <li key={n}>{n}</li>
            ))}
          </ul>
          <p className="leading-snug text-text-2">{hint}</p>
        </div>
      )}
    </Dropdown>
  );
}
