import { useTranslation } from 'react-i18next';
import type { Look } from '../../lib/ipc';

const LOOKS: Look[] = ['folder', 'dial', 'plain'];

/** Arayüz seçimi: her görünüşün küçük bir resmi ve adı. Seçim hemen uygulanır. */
export function LookPicker({ value, onChange }: { value: Look; onChange: (v: Look) => void }) {
  const { t } = useTranslation();
  return (
    <>
      <div role="radiogroup" aria-label={t('settings.look.title')} className="grid grid-cols-3 gap-2">
        {LOOKS.map((l) => (
          <button
            key={l}
            type="button"
            role="radio"
            aria-checked={l === value}
            onClick={() => onChange(l)}
            className={`flex cursor-pointer flex-col items-center gap-1.5 rounded-xl border p-1.5 pb-2 text-[13px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70 ${
              l === value ? 'border-accent bg-accent/12 font-semibold text-text' : 'border-line-2 text-text-2 hover:border-text-3 hover:text-text'
            }`}
          >
            <Preview look={l} />
            {t(`settings.look.${l}`)}
          </button>
        ))}
      </div>
      <p className="mt-2 text-xs text-text-3">{t(`settings.look.${value}Hint`)}</p>
    </>
  );
}

function Preview({ look }: { look: Look }) {
  return (
    <svg viewBox="0 0 96 56" aria-hidden="true" className="w-full rounded-md bg-bg">
      {look === 'folder' && (
        <>
          {(['image', 'video', 'audio'] as const).map((k, i) => (
            <g key={k} className={`pf-k-${k} fill-(--k)`} transform={`translate(${8 + i * 28} 15)`}>
              <path d="M0 3q0-3 3-3h7l4 5h9v3H0z" />
              <path className="opacity-80" d="M0 9h24v14q0 3-3 3H3q-3 0-3-3z" />
            </g>
          ))}
        </>
      )}
      {look === 'dial' &&
        Array.from({ length: 30 }, (_, i) => (
          <line
            key={i}
            x1="48"
            x2="48"
            y1="7"
            y2="13"
            strokeWidth="2"
            strokeLinecap="round"
            transform={`rotate(${i * 12} 48 28)`}
            className={`pf-k-${(['image', 'audio', 'document', 'video', 'pdf', 'gif'] as const)[Math.floor(i / 5)]} stroke-(--k)`}
          />
        ))}
      {look === 'plain' &&
        [14, 26, 38].map((y) => (
          <g key={y}>
            <rect x="12" y={y} width="12" height="6" rx="2" className="fill-text-3" />
            <rect x="29" y={y + 1.5} width="55" height="3" rx="1.5" className="fill-line-2" />
          </g>
        ))}
    </svg>
  );
}
