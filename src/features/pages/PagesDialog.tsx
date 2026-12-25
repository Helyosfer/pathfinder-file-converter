import { useCallback, useEffect, useImperativeHandle, useReducer, useRef, useState, type KeyboardEvent, type ReactNode, type Ref } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type PagesMode } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dialog } from '../../ui/Dialog';
import { AlertIcon, CheckIcon, CloseIcon, FolderIcon, PlusIcon, RedoIcon, RotateLeftIcon, RotateRightIcon, TrashIcon, UndoIcon, UploadIcon } from '../../ui/icons';
import { KindIcon } from '../../ui/kinds';
import { baseName } from '../convert/format';
import { Bar } from '../convert/JobProgress';
import { anyFileFailed, isBusy, type Job, type PagesTask } from '../convert/store';
import { isLoading, newEditor, pagesLeft, reducer, request, signedFiles, type Action, type Editor } from './model';
import { fileHue, PageGrid, type GridHandle } from './PageGrid';
import { useThumbs } from './thumbs';

export interface PagesHandle {
  /** Pencereye bırakılan dosyalar; PDF olmayanlar eklenmez, bildirilir. */
  add: (paths: string[]) => Promise<void>;
}

/** Küçük resimlerin uzun kenarı: hücredeki yerinin ekran yoğunluğu kadar katı. */
const SIDE = Math.round(180 * Math.min(2, Math.max(1, globalThis.devicePixelRatio || 1)));

/** Alttaki düğmeler dar pencerede küçülür: üçü de tek satıra sığar. */
const SAVE = 'px-2.5 text-[13px] max-sm:h-7.5 max-sm:px-2 max-sm:text-xs';

/** Pencere kapanırken geride kalan düzenleme. */
export interface Left {
  editor: Editor;
  /** Kaydedilerek kapandı. */
  saving: boolean;
}

/**
 * Sayfa düzenleyicisi: birleştirme, silme, sıralama, döndürme ve ayırma tek pencerede. Değişiklikler
 * yalnızca listededir; dosyalar kaydedilince, yeni dosya olarak yazılır.
 */
export function PagesDialog({
  files,
  saved,
  job,
  dropping,
  onSave,
  onCancel,
  onClose,
  ref,
}: {
  /** Açılışta yüklenecek PDF'ler; çıktı ilkinin adını alır. */
  files: { path: string; name: string }[];
  /** Kaydedilmeden kapatılmış düzenleme: kaldığı yerden sürer. */
  saved?: Editor;
  /** İlk dosyanın satırındaki iş. */
  job?: Job;
  /** Pencerenin üstünde dosya sürükleniyor. */
  dropping: boolean;
  onSave: (task: PagesTask) => void;
  onCancel: () => void;
  onClose: (left: Left | null) => void;
  ref: Ref<PagesHandle>;
}) {
  const { t } = useTranslation();
  const [editor, dispatch] = useReducer(reducer, saved ?? null, (s) => s ?? newEditor(files));
  const [notPdf, setNotPdf] = useState(false);
  const [said, setSaid] = useState('');
  /** "Seçilenleri ayır" pencereyi açık bırakır: sonucu burada gösterilir. */
  const [extracted, setExtracted] = useState(false);
  const loader = useThumbs(SIDE);
  const grid = useRef<GridHandle>(null);
  const count = useRef(editor.files.length);

  const load = useCallback((file: number, path: string, added: boolean) => {
    api.pdfInfo(path).then(
      (info) => dispatch({ type: 'loaded', file, info, added }),
      (e: unknown) => dispatch({ type: 'failed', file, error: typeof e === 'string' ? e : 'internal' }),
    );
  }, []);

  const start = useRef(editor.files);
  useEffect(() => {
    // Kapatılmış düzenlemenin dosyaları da okunur: bu arada değişmiş olabilirler.
    start.current.forEach((f, i) => load(i, f.path, false));
  }, [load]);

  const add = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      const infos = await api.inspect(paths);
      const pdfs = infos.filter((i) => i.format === 'pdf').map(({ path, name }) => ({ path, name }));
      setNotPdf(pdfs.length < infos.length);
      const first = count.current;
      count.current += pdfs.length;
      grid.current?.focus();
      dispatch({ type: 'add', files: pdfs });
      pdfs.forEach((f, i) => load(first + i, f.path, true));
    },
    [load],
  );
  useImperativeHandle(ref, () => ({ add }), [add]);

  const { pages, selected } = editor;
  const busy = !!job && isBusy(job);
  const ready = pages.length > 0 && !isLoading(editor) && !busy;
  const none = selected.size === 0;
  const many = editor.files.length > 1;
  const left = pagesLeft(editor);
  const signed = signedFiles(editor);
  const failed = editor.files.filter((f) => f.error);
  const changed = editor.files.filter((f) => f.changed);
  const notes = extracted && job?.state === 'done' ? (job.result.notes ?? []) : [];

  /** İşi yapar ve ekran okuyucuya ne olduğunu söyler. */
  const act = (a: Action) => {
    dispatch(a);
    if (none) return;
    // Aynı cümle yeniden okunsun diye sonuna görünmeyen bir boşluk eklenir.
    const say = (text: string) => setSaid((old) => (old === text ? `${text}\u00a0` : text));
    if (a.type === 'turn') say(t('pages.said.turned', { count: selected.size }));
    else if (a.type === 'remove') say(t('pages.said.removed', { count: selected.size }));
    else if (a.type === 'nudge' || a.type === 'drop') {
      const next = reducer(editor, a).pages;
      say(t('pages.said.moved', { n: next.findIndex((p) => selected.has(p.key)) + 1 }));
    }
  };
  /** Düğme işten sonra sönebilir; klavye ızgarada kalsın. */
  const actAndReturn = (a: Action) => {
    act(a);
    grid.current?.focus();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const ctrl = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (ctrl && key === 'z') act({ type: e.shiftKey ? 'redo' : 'undo' });
    else if (ctrl && key === 'y') act({ type: 'redo' });
    else if (ctrl && key === 'a') act({ type: 'all' });
    else if (!ctrl && !e.altKey && key === 'r') act({ type: 'turn', by: e.shiftKey ? -90 : 90 });
    else if (key === 'delete' || key === 'backspace') act({ type: 'remove' });
    else return;
    e.preventDefault();
  };

  const save = (mode: PagesMode, only: 'all' | 'selected') => {
    onSave({ op: 'pages', ...request(editor, only), mode, label: 'PDF' });
    if (only === 'all') return onClose({ editor, saving: true });
    setExtracted(true);
    // Basılan düğme iş sürerken söner.
    grid.current?.focus();
  };

  const close = () => {
    if (grid.current?.cancelDrag()) return;
    onClose(editor.past.length > 0 || editor.future.length > 0 ? { editor, saving: false } : null);
  };

  return (
    <Dialog
      full
      onKeyDown={onKeyDown}
      title={many ? t('pages.title') : `${t('pages.title')} · ${editor.files[0].name}`}
      onClose={close}
      icon={<KindIcon kind="pdf" className="text-(--k)" />}
      tools={
        <>
          {pages.length > 0 && <span className="shrink-0 text-xs text-text-2 tabular-nums">{t('pages.count', { count: pages.length })}</span>}
          <Button variant="secondary" className="ml-auto h-7 px-2.5 text-xs" onClick={() => void api.pickPdfs().then(add)}>
            <PlusIcon />
            {t('pages.add')}
          </Button>
          <Button variant="icon" aria-label={t('pages.close')} title={t('pages.close')} onClick={close}>
            <CloseIcon />
          </Button>
        </>
      }
      footer={
        <>
          {extracted && job && <Progress job={job} onCancel={onCancel} />}
          {!none && (
            <Button className={SAVE} disabled={!ready} onClick={() => save('single', 'selected')}>
              {t('pages.extract', { count: selected.size })}
            </Button>
          )}
          <Button className={SAVE} disabled={!ready || pages.length < 2} onClick={() => save('each', 'all')}>
            {t('pages.saveEach')}
          </Button>
          <Button variant="primary" className={`${SAVE} h-8 px-3.5`} disabled={!ready} onClick={() => save('single', 'all')}>
            {t('pages.saveOne')}
          </Button>
        </>
      }
    >
      <div className="relative flex min-h-0 flex-1 flex-col">
        <div role="toolbar" aria-label={t('pages.tools')} className="flex shrink-0 items-center gap-0.5 px-2.5 py-1.5">
          <Tool icon={<RotateLeftIcon />} label={t('pages.turnLeft')} keys="Shift+R" disabled={none} onClick={() => act({ type: 'turn', by: -90 })} />
          <Tool icon={<RotateRightIcon />} label={t('pages.turnRight')} keys="R" disabled={none} onClick={() => act({ type: 'turn', by: 90 })} />
          <Tool icon={<TrashIcon />} label={t('pages.remove')} keys="Delete" disabled={none} onClick={() => actAndReturn({ type: 'remove' })} />
          <span className="mx-1 h-4 w-px bg-line-2" />
          <Tool icon={<UndoIcon />} label={t('pages.undo')} keys="Ctrl+Z" disabled={editor.past.length === 0} onClick={() => actAndReturn({ type: 'undo' })} />
          <Tool icon={<RedoIcon />} label={t('pages.redo')} keys="Ctrl+Y" disabled={editor.future.length === 0} onClick={() => actAndReturn({ type: 'redo' })} />
          <span className="mr-1 ml-auto min-w-0 truncate pl-2 text-xs text-text-2 tabular-nums" title={none ? t('pages.keys') : undefined}>
            {none ? pages.length > 0 && t('pages.hint') : t('pages.selected', { count: selected.size })}
          </span>
          {selected.size < pages.length && (
            <Button variant="ghost" className="h-7 px-2 text-xs" title="Ctrl+A" onClick={() => actAndReturn({ type: 'all' })}>
              {t('pages.selectAll')}
            </Button>
          )}
          {!none && (
            <Button variant="ghost" className="h-7 px-2 text-xs" onClick={() => actAndReturn({ type: 'none' })}>
              {t('pages.selectNone')}
            </Button>
          )}
        </div>
        {many && (
          <ul aria-label={t('pages.files')} className="flex max-h-15 shrink-0 flex-wrap gap-1 overflow-y-auto px-3 pb-2">
            {editor.files.map((f, i) => {
              const own = left[i];
              return (
                <li key={i} className={`${fileHue(i)} ${own > 0 || !f.info ? '' : 'opacity-50'}`}>
                  <button
                    type="button"
                    disabled={own === 0}
                    title={`${f.info ? `${t('pages.pickFile', { name: f.name })}\n` : ''}${f.path}`}
                    className="flex h-6 max-w-52 cursor-pointer items-center gap-1.5 rounded-full border border-line-2 bg-raised px-2 text-[11.5px] text-text outline-none hover:border-(--k) focus-visible:ring-2 focus-visible:ring-accent/70 disabled:cursor-default disabled:hover:border-line-2"
                    onClick={() => actAndReturn({ type: 'pickFile', file: i })}
                  >
                    {f.error ? (
                      <AlertIcon className="shrink-0 text-danger" />
                    ) : (
                      <span className={`size-2 shrink-0 rounded-full bg-(--k) ${f.info ? '' : 'animate-pulse'}`} />
                    )}
                    <span dir="auto" className="truncate">
                      {f.name}
                    </span>
                    {f.info && <span className="shrink-0 text-text-2 tabular-nums">{own}</span>}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        <div className="relative flex min-h-0 flex-1 flex-col border-t border-line bg-bg/50">
          <PageGrid ref={grid} editor={editor} dispatch={act} many={many} loader={loader} />
          {pages.length === 0 && (
            <div className="pointer-events-none absolute inset-0 grid place-items-center p-6 text-center text-[13px] text-text-2">
              {isLoading(editor) ? t('pages.loading') : failed.length < editor.files.length && t('pages.empty')}
            </div>
          )}
        </div>
        {(failed.length > 0 || changed.length > 0 || notPdf || signed.length > 0 || notes.length > 0) && (
          // Çok sayıda uyarı sayfaların yerini almasın: kendi içinde kayar, son satır yarım görünür.
          <div className="flex max-h-21.5 shrink-0 flex-col overflow-y-auto border-t border-line px-3.5 py-1 [@media(max-height:480px)]:max-h-15">
            {changed.length > 0 && <Notice tone="warn">{t('pages.changed', { names: changed.map((f) => f.name).join(', ') })}</Notice>}
            {signed.length > 0 && <Notice tone="warn">{t('pages.signed', { names: signed.map((f) => f.name).join(', ') })}</Notice>}
            {notes.length > 0 && <Notice tone="warn">{t('row.notes', { list: notes.map((n) => t(`row.note.${n}`)).join(', ') })}</Notice>}
            {notPdf && <Notice tone="danger">{t('pages.notPdf')}</Notice>}
            {failed.map((f, i) => (
              <Notice key={i} tone="danger">
                {t('pages.failed', { name: f.name, reason: t(f.error === 'encrypted' ? 'pages.locked' : `errors.${f.error}`, { defaultValue: t('errors.internal') }) })}
              </Notice>
            ))}
          </div>
        )}
        <p role="status" className="sr-only">
          {said}
        </p>
        {dropping && (
          <div className="pointer-events-none absolute inset-2 z-20 grid place-items-center rounded-xl border-2 border-dashed border-accent bg-bg/85">
            <p className="flex items-center gap-2.5 text-base font-semibold text-accent-ink">
              <UploadIcon className="text-xl" />
              {t('pages.drop')}
            </p>
          </div>
        )}
      </div>
    </Dialog>
  );
}

function Tool({ icon, label, keys, ...rest }: { icon: ReactNode; label: string; keys: string; disabled: boolean; onClick: () => void }) {
  return (
    <Button variant="ghost" className="h-7 px-2 text-xs" title={`${label} (${keys})`} aria-keyshortcuts={keys.replace('Ctrl', 'Control')} {...rest}>
      <span className="text-[15px]">{icon}</span>
      {/* Dar pencerede yalnız simge. */}
      <span className="max-md:sr-only">{label}</span>
    </Button>
  );
}

function Notice({ tone, children }: { tone: 'danger' | 'warn'; children: string }) {
  return (
    <p role="alert" className="flex shrink-0 items-start gap-2 py-0.5 text-xs leading-relaxed text-text">
      <AlertIcon className={`mt-1 shrink-0 ${tone === 'danger' ? 'text-danger' : 'text-(--color-k-doc)'}`} />
      <span className="min-w-0">{children}</span>
    </p>
  );
}

/** "Seçilenleri ayır"ın durumu; iş, dosyanın satırındaki işin aynısıdır. */
function Progress({ job, onCancel }: { job: Job; onCancel: () => void }) {
  const { t } = useTranslation();
  if (isBusy(job)) {
    const pct = Math.round(job.progress * 100);
    const running = job.state === 'running';
    return (
      <div className="mr-auto flex min-w-0 items-center gap-2 text-xs text-text-2">
        <Bar mode={running ? 'determinate' : 'waiting'} pct={pct} label={t('pages.savingHead')} className="w-24 max-sm:w-10" />
        <span className="shrink-0 tabular-nums">{running ? t('row.pct', { pct }) : t('row.queued')}</span>
        <Button variant="icon" aria-label={t('row.cancel')} title={t('row.cancel')} onClick={onCancel}>
          <CloseIcon />
        </Button>
      </div>
    );
  }
  if (job.state === 'failed') {
    const reason = t(`errors.${job.error}`, { defaultValue: t('errors.internal') });
    const text = anyFileFailed(job.task, job.error) ? t('pages.oneFailed', { reason }) : reason;
    return (
      <p role="alert" className="mr-auto flex min-w-0 items-center gap-1.5 text-xs text-danger" title={text}>
        <AlertIcon className="shrink-0" />
        <span className="line-clamp-2">{text}</span>
      </p>
    );
  }
  if (job.state !== 'done') return null;
  const file = job.result.files[0];
  const name = baseName(file);
  return (
    <div className="mr-auto flex min-w-0 items-center gap-1 text-xs text-ok">
      <CheckIcon className="shrink-0" />
      <p role="status" dir="auto" className="min-w-0 truncate" title={t('row.done', { name })}>
        <span className="sr-only">{t('row.done', { name })}</span>
        <span aria-hidden="true">{name}</span>
      </p>
      <Button variant="icon" aria-label={t('row.reveal')} title={t('row.reveal')} onClick={() => void api.reveal(file)}>
        <FolderIcon />
      </Button>
    </div>
  );
}
