import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../../ui/Button';
import { Dropdown } from '../../ui/Dropdown';
import { ChevronIcon, ShrinkIcon } from '../../ui/icons';
import { formatSize, MAX_MB, MB, MIN_MB, parseMb } from './format';

const PRESETS = [1, 2, 5];

/** "Küçült" düğmesi ve menüsü: hazır sınırlar (1/2/5 MB) ya da elle MB. */
export function CompressMenu({
  onPick,
  note,
  bulk = false,
}: {
  onPick: (maxBytes: number) => void;
  /** Çıktı biçimi değişecekse açıklama ("JPG olarak kaydedilir"). */
  note?: string;
  /** Toplu şeritte "Küçült ▾". */
  bulk?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const [text, setText] = useState('');
  const [bad, setBad] = useState(false);

  return (
    <Dropdown
      label={t('compress.title')}
      kind="dialog"
      className="w-60 p-3"
      trigger={(p) => (
        <Button
          ref={p.ref}
          variant={bulk ? 'secondary' : 'ghost'}
          aria-expanded={p.open}
          aria-haspopup="dialog"
          onClick={p.toggle}
          title={t('compress.button')}
          className={`${bulk ? 'h-7 px-2.5 text-[12px]' : 'h-7 px-2 text-[12px]'} ${p.open ? 'bg-raised text-text' : ''}`}
        >
          <ShrinkIcon />
          {/* Dar pencerede satır taşmasın: yalnız simge görünür. */}
          <span className="max-sm:sr-only">{t('compress.button')}</span>
          {bulk && <ChevronIcon className={`transition-transform max-sm:hidden ${p.open ? 'rotate-180' : ''}`} />}
        </Button>
      )}
    >
      {(close) => {
        const pick = (bytes: number) => {
          close();
          setText('');
          setBad(false);
          onPick(bytes);
        };
        const submit = () => {
          const v = parseMb(text);
          if (v === null) setBad(true);
          else pick(v);
        };
        return (
          <div className="flex flex-col gap-2.5">
            <p className="text-[12px] font-medium tracking-wide text-text-3 uppercase">{t('compress.title')}</p>
            <div className="grid grid-cols-3 gap-1.5">
              {PRESETS.map((mb) => (
                <Button key={mb} variant="target" className="h-8 w-auto" onClick={() => pick(mb * MB)}>
                  {formatSize(mb * MB, i18n.language)}
                </Button>
              ))}
            </div>
            <form
              className="flex items-center gap-1.5"
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <label className="relative min-w-0 flex-1">
                <span className="sr-only">{t('compress.custom')}</span>
                <input
                  value={text}
                  inputMode="decimal"
                  placeholder={t('compress.custom')}
                  aria-invalid={bad}
                  onChange={(e) => {
                    setText(e.target.value);
                    setBad(false);
                  }}
                  className={`h-8 w-full rounded-md border bg-bg pr-8 pl-2.5 text-sm text-text outline-none placeholder:text-text-3 focus:border-accent ${
                    bad ? 'border-danger' : 'border-line-2'
                  }`}
                />
                <span className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-xs text-text-3">MB</span>
              </label>
              <Button type="submit" variant="primary" className="h-8 px-3">
                {t('compress.go')}
              </Button>
            </form>
            {bad && (
              <p role="alert" className="text-xs text-danger">
                {t('compress.invalid', {
                  min: new Intl.NumberFormat(i18n.language).format(MIN_MB),
                  max: new Intl.NumberFormat(i18n.language).format(MAX_MB),
                })}
              </p>
            )}
            {note && <p className="text-xs leading-snug text-text-3">{note}</p>}
          </div>
        );
      }}
    </Dropdown>
  );
}
