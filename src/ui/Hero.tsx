import type { CSSProperties, ReactNode } from 'react';
import type { Look } from '../lib/ipc';
import { UploadIcon } from './icons';
import { hue, KIND_PATHS, type Hue } from './kinds';

/** Boş ekranın çizimi; seçili sekmenin türünü renginden belli eder. */
export function Hero({ look, kind }: { look: Look; kind: Hue }) {
  if (look === 'dial') {
    return (
      <Dial kind={kind} className="size-41 [@media(max-height:560px)]:size-26">
        <UploadIcon className="text-[44px] [@media(max-height:560px)]:text-3xl" />
      </Dial>
    );
  }
  if (look === 'plain') {
    return (
      <div className="flex size-16 items-center justify-center rounded-2xl border border-line-2 bg-raised text-3xl text-(--k)">
        <UploadIcon />
      </div>
    );
  }
  return <Folder kind={kind} />;
}

const SHEETS: Hue[] = ['image', 'video', 'pdf', 'audio', 'document'];
/** Tek türün sekmesinde her kâğıdın ne kadar boyandığı (%): kenardaki rengin kendisi, ortadaki en açık. */
const TONES = [100, 82, 65, 82, 100];

/** İçinden belge çıkan açık klasör. Klasör her sekmede aynı mordur, türün rengini kâğıtlar taşır. */
function Folder({ kind }: { kind: Hue }) {
  return (
    <svg
      viewBox="0 0 240 158"
      aria-hidden="true"
      className="pf-hero h-41 shrink-0 overflow-visible [@media(max-height:560px)]:h-26"
    >
      <path className="fill-(--all) opacity-55" d="M48 62q0-8 8-8h36q5 0 8 4l6 8h78q8 0 8 8v68q0 8-8 8H56q-8 0-8-8z" />
      {SHEETS.map((k, i) => {
        const shown = kind === 'all' ? k : kind;
        return (
          <g key={k} className="pf-sheet" style={{ transitionDelay: `${Math.abs(i - 2) * 30}ms` }}>
            <g
              className={`${hue(shown)} ${kind === 'all' ? '' : 'pf-toned'}`}
              style={{ '--tone': `${TONES[i]}%` } as CSSProperties}
              transform={`rotate(${(i - 2) * 15} 120 180) translate(98 16)`}
            >
              <path className="pf-paper" d="M4 0h26l14 14v66q0 4-4 4H4q-4 0-4-4V4q0-4 4-4z" />
              <path className="pf-fold" d="M30 0v10q0 4 4 4h10z" />
              <path
                transform="translate(12 22) scale(.86)"
                d={KIND_PATHS[shown]}
                className="pf-ink fill-none"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </g>
          </g>
        );
      })}
      <path className="pf-front" d="M38 92q-1-8 7-8h150q8 0 7 8l-7 51q-1 7-8 7H53q-7 0-8-7z" />
      <path
        className="fill-none stroke-(--on-k)"
        strokeWidth="4.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        d="M120 132v-28m0 0-10 10m10-10 10 10"
      />
    </svg>
  );
}

const DIAL: Hue[] = ['image', 'audio', 'document', 'video', 'pdf', 'gif'];
const TICKS = 72;

/**
 * Çentikli kadran: her tür kendi renginde bir yay. Tek bir türün sekmesinde bütün kadran o renktedir.
 */
function Dial({ kind, className, children }: { kind: Hue; className: string; children: ReactNode }) {
  return (
    <div className={`relative grid shrink-0 place-items-center ${className}`}>
      <svg viewBox="-60 -60 120 120" aria-hidden="true" className="absolute inset-0 size-full">
        {Array.from({ length: TICKS }, (_, i) => {
          const k = kind === 'all' ? DIAL[Math.floor((i / TICKS) * DIAL.length)] : kind;
          return (
            <line
              key={i}
              y1="-57"
              y2={i % 6 === 0 ? -47 : -50}
              transform={`rotate(${(i + 0.5) * (360 / TICKS)})`}
              className={`${hue(k)} stroke-(--k)`}
              strokeWidth="1.9"
              strokeLinecap="round"
            />
          );
        })}
      </svg>
      <div className="pf-dial grid size-[68%] place-items-center rounded-full">{children}</div>
    </div>
  );
}
