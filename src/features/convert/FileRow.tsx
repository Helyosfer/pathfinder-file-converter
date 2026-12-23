import { Thumbnail } from "./Thumbnail";
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type Format, type Kind, type Suggestion } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { AlertIcon, CheckIcon, CloseIcon, FolderIcon, RefreshIcon } from '../../ui/icons';
import { CompressMenu } from './CompressMenu';
import { JobProgress } from './JobProgress';
import { baseName, formatSize } from './format';
import { canCompress, compressTask, isBusy, offersJpg, taskLabel, type Item, type Task } from './store';
import { TargetButtons } from './TargetButtons';

export const BADGE: Record<Kind, string> = {
  image: 'bg-k-image/12 text-k-image',
  video: 'bg-k-video/12 text-k-video',
  audio: 'bg-k-audio/12 text-k-audio',
  pdf: 'bg-k-pdf/12 text-k-pdf',
  document: 'bg-k-doc/12 text-k-doc',
};

export interface RowActions {
  thumbnails?: boolean;
  onConvert: (path: string, target: Suggestion) => void;
  onCompress: (path: string, maxBytes: number, to?: Format | null) => void;
  onRetry: (path: string, task: Task) => void;
  onCancel: (id: string) => void;
  onReset: (path: string) => void;
  onRemove: (path: string) => void;
}

/** Dosyanın kendisinden gelen, yeniden denemekle değişmeyecek hatalar: "Tekrar dene" gösterilmez. */
const FINAL_ERRORS = new Set(['hdr', 'noVideo', 'noAudio', 'highBitDepth', 'encrypted']);

interface RowProps {
  item: Item;
  highlight?: Format | null;
  /** İş arka uçta çalışıyor (bkz. `startedIds`); değilse sırada bekliyor. */
  started?: boolean;
}

/** Tek satırlık dosya: rozet, ad, boyut; sağda duruma göre hedefler, ilerleme ya da sonuç. */
export function FileRow({ item, highlight, started, thumbnails, ...act }: RowProps & RowActions) {
  const { t, i18n } = useTranslation();
  const { info, job } = item;
  const busy = isBusy(job);

  return (
    <li className="group flex min-h-12 items-center gap-3 px-3 py-1.5 hover:bg-raised/40" aria-busy={busy}>
      <Thumbnail enabled={!!thumbnails} info={info}>
      <span
        className={`flex h-6 w-12 shrink-0 items-center justify-center rounded-md text-[10.5px] font-bold tracking-wider ${
          info.kind ? BADGE[info.kind] : 'bg-raised text-text-3'
        }`}
      >
        {info.label ?? '?'}
      </span>
      </Thumbnail>
      <div className="flex min-w-36 flex-1 items-baseline gap-2">
        <span className="truncate text-[13.5px] font-medium text-text" title={info.name}>
          {info.name}
        </span>
        <span className="shrink-0 text-xs text-text-3 tabular-nums">{formatSize(info.size, i18n.language)}</span>
        {info.extMismatch && info.label && (
          <span className="truncate text-xs text-accent-ink" title={t('row.mismatch', { label: info.label })}>
            {t('row.mismatch', { label: info.label })}
          </span>
        )}
      </div>
      <End item={item} highlight={highlight} started={started} {...act} />
      {!busy && (
        <Button
          variant="icon"
          aria-label={t('row.remove')}
          title={t('row.remove')}
          className="opacity-60 group-hover:opacity-100 focus-visible:opacity-100"
          onClick={() => act.onRemove(info.path)}
        >
          <CloseIcon />
        </Button>
      )}
    </li>
  );
}

function End({ item, highlight, started = false, ...act }: RowProps & RowActions) {
  const { t, i18n } = useTranslation();
  const { info, job } = item;
  const size = (b: number) => formatSize(b, i18n.language);

  if (info.error) {
    return (
      <Status icon={<AlertIcon className="shrink-0" />} tone="muted">
        {t(`errors.${info.error}`, { label: info.label ?? '' })}
      </Status>
    );
  }

  const again = (
    <Button variant="icon" aria-label={t('row.again')} title={t('row.again')} onClick={() => act.onReset(info.path)}>
      <RefreshIcon />
    </Button>
  );

  switch (job.state) {
    case 'idle': {
      const compressible = canCompress(item);
      const ct = compressible ? compressTask(info, 1) : null;
      const note =
        info.kind === 'pdf'
          ? t('compress.pdfNote')
          : ct?.op === 'compress' && ct.to
            ? t('compress.savedAs', { label: ct.label })
            : undefined;
      return (
        <div className="flex shrink-0 items-center gap-1.5">
          <TargetButtons
            label={t('row.convertTo', { name: info.name })}
            targets={info.targets}
            highlight={highlight}
            onPick={(s) => act.onConvert(info.path, s)}
          />
          {compressible && (
            <CompressMenu note={note} onPick={(bytes) => act.onCompress(info.path, bytes)} />
          )}
        </div>
      );
    }

    case 'queued':
    case 'running': {
      const pct = Math.round(job.progress * 100);
      // Çalışıyor = arka uçtan olay geldi (başlangıçtaki 0 dahil); gerçek ilerleme ise 0'dan büyük
      // ilk değerle başlar. Arada (ön okuma, palet geçişi) çubuk belirsiz kayar.
      const reported = job.state === 'running' && job.progress > 0;
      const head =
        job.task.op === 'compress'
          ? t('row.compressingHead', { limit: size(job.task.maxBytes) })
          : t('row.runningHead', { label: taskLabel(job.task) });
      const waitingText = job.waitingForGpu ? t('row.gpuWaiting') : t('row.queued');
      const sentence = job.waitingForGpu
        ? t('row.gpuWaitingHint')
        : !(started || reported)
          ? waitingText
          : job.task.op === 'compress'
            ? t('row.compressing', { limit: size(job.task.maxBytes), pct })
            : t('row.running', { label: taskLabel(job.task), pct });
      return (
        <div className="flex shrink-0 items-center gap-2.5">
          <JobProgress
            started={started || job.state === 'running'}
            reported={reported}
            progress={job.progress}
            samples={job.samples}
            beganAt={job.beganAt}
            head={head}
            sentence={sentence}
            waitingText={waitingText}
          />
          <Button
            variant="ghost"
            className="h-7 px-2 text-xs"
            aria-label={t('row.cancelFile', { name: info.name })}
            onClick={() => act.onCancel(item.id)}
          >
            {t('row.cancel')}
          </Button>
        </div>
      );
    }

    case 'done': {
      const { files, dir, compress } = job.result;
      const shown = dir ?? files[0];
      let text: string;
      if (compress) {
        text = t('row.compressed', {
          name: baseName(compress.file),
          before: size(compress.before),
          after: size(compress.after),
        });
      } else if (dir) {
        text = t('row.donePages', { count: files.length, name: baseName(dir) });
      } else {
        text = t('row.done', { name: baseName(files[0] ?? '') });
      }
      return (
        <div className="flex min-w-0 shrink items-center gap-1.5">
          <Status icon={<CheckIcon className="shrink-0" />} tone="ok">
            {text}
          </Status>
          {compress && (
            <span className="shrink-0 rounded bg-raised px-1.5 py-0.5 text-[11px] text-text-2">
              {t(info.kind === 'pdf' ? `compress.pdfMethod.${compress.method}` : `compress.method.${compress.method}`)}
            </span>
          )}
          {shown && (
            <Button
              variant="secondary"
              className="ml-1 h-7 px-2 text-xs sm:px-2.5"
              aria-label={t('row.reveal')}
              title={t('row.reveal')}
              onClick={() => void api.reveal(shown)}
            >
              <FolderIcon />
              {/* Dar pencerede yalnızca simge: sonuç adı okunabilsin. */}
              <span className="hidden sm:inline">{t('row.reveal')}</span>
            </Button>
          )}
          {again}
        </div>
      );
    }

    case 'failed': {
      const { task, error } = job;
      if (task.op === 'compress' && error === 'alreadySmall') {
        return (
          <div className="flex min-w-0 shrink items-center gap-1.5">
            <Status icon={<CheckIcon className="shrink-0" />} tone="muted">
              {t('compress.alreadySmall', { limit: size(task.maxBytes) })}
            </Status>
            {again}
          </div>
        );
      }
      if (task.op === 'compress' && error === 'signed') {
        // İmzalı PDF: yeniden denemek aynı sonucu verir.
        return (
          <div className="flex min-w-0 shrink items-center gap-1.5">
            <Status icon={<AlertIcon className="shrink-0" />} tone="warn">
              {t('compress.signed')}
            </Status>
          </div>
        );
      }
      if (task.op === 'compress' && error === 'cannotReach') {
        const asJpg = offersJpg(task, info);
        return (
          <div className="flex min-w-0 shrink items-center gap-1.5">
            <Status icon={<AlertIcon className="shrink-0" />} tone="warn">
              {info.kind === 'pdf'
                ? t('compress.cannotReachPdf', { limit: size(task.maxBytes) })
                : t('compress.cannotReach', { label: task.label, limit: size(task.maxBytes) })}
            </Status>
            {asJpg && (
              <Button
                variant="secondary"
                className="h-7 px-2.5 text-xs"
                onClick={() => act.onCompress(info.path, task.maxBytes, 'jpeg')}
              >
                {t('compress.asJpg')}
              </Button>
            )}
            {again}
          </div>
        );
      }
      return (
        <div className="flex min-w-0 shrink items-center gap-1.5">
          <Status icon={<AlertIcon className="shrink-0" />} tone="danger">
            {t(`errors.${error}`, { defaultValue: t('errors.internal') })}
          </Status>
          {!FINAL_ERRORS.has(error) && (
            <Button variant="secondary" className="h-7 px-2.5 text-xs" onClick={() => act.onRetry(info.path, task)}>
              {t('row.retry')}
            </Button>
          )}
          {again}
        </div>
      );
    }

    case 'cancelled':
      return (
        <div className="flex shrink-0 items-center gap-1.5">
          <span className="text-xs text-text-3">{t('row.cancelled')}</span>
          {again}
        </div>
      );
  }
}

const TONE = {
  ok: 'text-ok',
  danger: 'text-danger',
  warn: 'text-text',
  muted: 'text-text-3',
};

function Status({ icon, tone, children }: { icon: ReactNode; tone: keyof typeof TONE; children: string }) {
  return (
    <p className={`flex min-w-0 items-center gap-1.5 text-xs ${TONE[tone]}`} title={children}>
      {icon}
      <span className="line-clamp-2">{children}</span>
    </p>
  );
}
