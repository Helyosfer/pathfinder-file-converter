import { useEffect, useId, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import { api, type EbookLayout, type EbookPreview, type FileInfo } from '../../lib/ipc';
import { Button } from '../../ui/Button';
import { Dialog } from '../../ui/Dialog';
import { ChevronIcon } from '../../ui/icons';
import { hue } from '../../ui/kinds';
import { BookCover } from './BookCover';
import { Chapters } from './Chapters';
import { chosenFields, languageOptions, pictureUrl, stem, UNTOUCHED, type Choice, type Draft } from './ebook';

interface Picked {
  url: string;
  width: number;
  height: number;
}

/** Bundan küçük kapak telefonda bulanık görünür. */
const SHARP = { width: 600, height: 800 };

const inputCls =
  'h-9 w-full rounded-md border border-line-2 bg-bg px-2.5 text-[13px] text-text outline-none placeholder:text-text-3 focus:border-accent';

/**
 * E-kitap ayarları: ad, yazar, dil, kapak ve bölümler. Alanlar belgeden önerilenlerle dolu gelir;
 * hiçbirine dokunmadan da kitap oluşturulabilir. Bölüm listesi, seçilen bölme biçimiyle kitaba
 * girecek listenin kendisidir (`ebook_preview`).
 */
export function EbookDialog({
  info,
  kept,
  outDir,
  author,
  lastAuthor,
  dragging,
  coverDrop,
  onClose,
  onCreate,
}: {
  info: FileInfo;
  /** Bu dosya için daha önce seçilenler. */
  kept?: Choice;
  /** Kitabın yazılacağı klasör (`null`: belgenin yanı). */
  outDir: string | null;
  /** Hatırlanan yazar; boş metin: kişi önerilen adı silmişti. */
  author?: string;
  /** Hatırlanan yoksa ve belgede yazar yazmıyorsa önerilen ad. */
  lastAuthor: string;
  /** Pencerenin üstünde dosya sürükleniyor. */
  dragging: boolean;
  coverDrop: RefObject<((path: string) => void) | null>;
  /** `left`: formun son hâli bu dosya için saklansın (dışarı tıklama ve Escape; "Vazgeç" bırakır). */
  onClose: (left?: Choice) => void;
  onCreate: (choice: Choice, suggestedAuthor: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const [form, note] = [useId(), useId()];
  const [preview, setPreview] = useState<EbookPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Önceki önerilerden bir şey kalmaz: belge bu arada düzeltilmiş olabilir.
  const [draft, setDraft] = useState<Draft>({
    ...UNTOUCHED,
    title: stem(info.name),
    author: author ?? '',
    ...(kept && chosenFields(kept)),
  });
  const typed = useRef(new Set(kept?.typed));
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => {
    typed.current.add(key);
    setDraft((d) => ({ ...d, [key]: value }));
  };

  useEffect(() => {
    let gone = false;
    api.ebookPreview(info.path, outDir).then(
      (p) => {
        if (gone) return;
        setPreview(p);
        // Belge okunurken yazılana dokunulmaz.
        const own = <K extends keyof Draft>(key: K, now: Draft[K], found: Draft[K]) =>
          typed.current.has(key) ? now : found;
        setDraft((d) => ({
          ...d,
          title: own('title', d.title, p.title),
          author: own('author', d.author, author ?? p.author ?? lastAuthor),
          language: own('language', d.language, p.language),
        }));
      },
      (e: unknown) => {
        if (!gone) setError(typeof e === 'string' ? e : 'internal');
      },
    );
    return () => {
      gone = true;
    };
  }, [info.path, outDir, author, lastAuthor]);

  // --- kapak
  const [picked, setPicked] = useState<Picked | null>(null);
  const [coverState, setCoverState] = useState<'ready' | 'busy' | 'failed'>('ready');
  const turn = useRef(0);
  const choose = async (path: string) => {
    const mine = ++turn.current;
    setCoverState('busy');
    try {
      const c = await api.ebookCover(path);
      if (mine !== turn.current) return;
      setPicked({ url: pictureUrl(c.image), width: c.width, height: c.height });
      setDraft((d) => ({ ...d, cover: path }));
      setCoverState('ready');
    } catch {
      if (mine !== turn.current) return;
      // Önceki kapak yerinde kalır; yalnız hiç gösterilememiş olan (yeniden açılan pencere) düşer.
      if (!picked) setDraft((d) => ({ ...d, cover: null }));
      setCoverState('failed');
    }
  };
  const pick = async () => {
    const path = await api.pickPicture(t('kinds.image'));
    if (path) await choose(path);
  };
  const drop = () => {
    turn.current += 1;
    setPicked(null);
    setCoverState('ready');
    setDraft((d) => ({ ...d, cover: null }));
  };
  useEffect(() => {
    coverDrop.current = (path) => void choose(path);
    return () => {
      coverDrop.current = null;
    };
  });
  const keptCover = kept?.draft.cover;
  useEffect(() => {
    if (keptCover) void choose(keptCover);
    // Yalnız pencere açılırken.
  }, []);

  const caption = () => {
    if (coverState === 'failed') return t('ebook.cover.failed');
    if (dragging) return t('ebook.cover.drop');
    if (coverState === 'busy') return t('ebook.cover.reading');
    if (!picked) return t(preview?.ownCover ? 'ebook.cover.own' : 'ebook.cover.none');
    const { width, height } = picked;
    if (width < SHARP.width || height < SHARP.height) return t('ebook.cover.small', { width, height });
    if (width > height) return t('ebook.cover.wide');
    return preview?.ownCover ? t('ebook.cover.both') : null;
  };
  const own = useMemo(() => (preview?.cover ? pictureUrl(preview.cover) : null), [preview]);
  const suggested = author ?? preview?.author ?? (preview ? lastAuthor : '');
  // Word yazarı bilgisayarın hesabından alır: takma adla yazan kişi gerçek adını fark etsin.
  const fromDocument = author === undefined && !!preview?.author && draft.author === preview.author;
  const keptLanguage = kept?.typed.has('language') ? kept.draft.language : undefined;
  const saved = preview ? t('ebook.file', { name: preview.file }) : undefined;
  const submit = () => {
    if (error || coverState === 'busy') return;
    // Belge daha okunurken oluşturulursa dosya adı kişinin yazdığı ad sayılmaz.
    const now = preview || typed.current.has('title') ? draft : { ...draft, title: '' };
    onCreate({ draft: now, typed: typed.current }, suggested);
  };

  return (
    <Dialog
      wide
      title={t('ebook.title')}
      onClose={() => onClose(preview ? { draft, typed: typed.current } : undefined)}
      footer={
        <>
          <span className="min-w-0 flex-1 basis-32 self-center truncate text-xs text-text-3" title={saved}>
            {saved}
          </span>
          <Button variant="ghost" className="h-9" onClick={() => onClose()}>
            {t('ebook.cancel')}
          </Button>
          <Button variant="primary" type="submit" form={form} disabled={!!error || coverState === 'busy'}>
            {t('ebook.create')}
          </Button>
        </>
      }
    >
      {/* Geniş pencerede solda kapak ve düğmeleri, sağda alanlar ve bölümler; dar pencerede kapağın
          düğmeleri alanların altına, bölümler bütün genişliğe geçer. */}
      <form
        id={form}
        className={`${hue('document')} grid grid-cols-[6rem_minmax(0,1fr)] gap-x-4 gap-y-3 py-1 sm:grid-cols-[8rem_minmax(0,1fr)] sm:grid-rows-[auto_auto_1fr] sm:gap-x-5`}
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <BookCover
          url={picked?.url ?? own}
          title={draft.title.trim() || preview?.title || stem(info.name)}
          author={draft.author.trim()}
          dropping={dragging}
          onClick={() => void pick()}
          className="row-span-2"
        />

        <div className="flex min-w-0 flex-col gap-3">
          <Field label={t('ebook.name')}>
            <input
              data-autofocus
              dir="auto"
              value={draft.title}
              maxLength={300}
              placeholder={preview?.title}
              onChange={(e) => set('title', e.target.value)}
              className={inputCls}
            />
          </Field>
          <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-3 sm:grid-cols-[minmax(0,1fr)_9.5rem]">
            <Field label={t('ebook.author')} note={fromDocument && t('ebook.authorFrom')} noteId={note}>
              <input
                aria-describedby={fromDocument ? note : undefined}
                dir="auto"
                value={draft.author}
                maxLength={200}
                placeholder={t('ebook.authorHint')}
                onChange={(e) => set('author', e.target.value)}
                className={inputCls}
              />
            </Field>
            <Field label={t('ebook.language')}>
              <span className="relative">
                <select
                  value={draft.language}
                  onChange={(e) => set('language', e.target.value)}
                  className={`${inputCls} cursor-pointer appearance-none truncate pr-8`}
                >
                  {languageOptions(keptLanguage ?? preview?.language ?? draft.language, i18n.language).map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label ?? (preview || error ? t('ebook.unknown') : '…')}
                    </option>
                  ))}
                </select>
                <ChevronIcon className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-text-3" />
              </span>
            </Field>
          </div>
        </div>

        <div
          role="group"
          aria-label={t('ebook.cover.label')}
          className="col-start-2 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1.5 sm:col-start-1 sm:row-start-3 sm:flex-col sm:text-center"
        >
          <div className="flex gap-1">
            <Button variant="secondary" className="h-7 px-2.5 text-xs" onClick={() => void pick()}>
              {t(picked ? 'ebook.cover.change' : 'ebook.cover.choose')}
            </Button>
            {picked && (
              <Button variant="ghost" className="h-7 px-2 text-xs" onClick={drop}>
                {t('ebook.cover.remove')}
              </Button>
            )}
          </div>
          <p
            role={coverState === 'failed' ? 'alert' : undefined}
            className={`min-w-0 flex-1 text-[11px] leading-snug text-balance ${coverState === 'failed' ? 'text-danger' : 'text-text-3'}`}
          >
            {caption()}
          </p>
        </div>

        <Chapters
          value={draft.chapters}
          found={preview?.chapters ?? null}
          error={error}
          onChange={(chapters: EbookLayout) => set('chapters', chapters)}
          className="col-span-2 sm:col-span-1 sm:col-start-2 sm:row-span-2 sm:row-start-2"
        />
      </form>
    </Dialog>
  );
}

function Field({
  label,
  note,
  noteId,
  children,
}: {
  label: string;
  /** Etiketin karşısındaki kısa açıklama; alanın adına karışmaz (`aria-describedby` ile okunur). */
  note?: string | false;
  noteId?: string;
  children: ReactNode;
}) {
  return (
    <label className="flex min-w-0 flex-col gap-1">
      <span className="flex justify-between gap-3 text-xs font-medium text-text-2">
        {label}
        {note && (
          <span id={noteId} aria-hidden="true" className="truncate font-normal text-text-3">
            {note}
          </span>
        )}
      </span>
      {children}
    </label>
  );
}
