import { useCallback, useRef, useState } from 'react';
import type { FileInfo, Settings } from '../../lib/ipc';
import type { Converter } from '../convert/useConverter';
import { resolveOutDir } from '../settings/settings';
import type { SettingsApi } from '../settings/useSettings';
import { authorToRemember, chosenOptions, isChosen, toOptions, type Choice } from './ebook';

/**
 * E-kitap ayarları penceresi: hangi dosya için açık, bu oturumda o dosyaya ne seçilmişti (kitabı
 * beğenmeyip dönen ya da pencereyi yanlışlıkla kapatan kişi baştan yazmasın) ve sonraki kitap için
 * hatırlanan yazar.
 */
export function useEbook(
  settings: Settings,
  save: SettingsApi['save'],
  { items, createEbook }: Pick<Converter, 'items' | 'createEbook'>,
) {
  const [info, setInfo] = useState<FileInfo | null>(null);
  const kept = useRef(new Map<string, Choice & { info: FileInfo }>());
  /** Bu oturumda son kullanılan yazar: yazarını yazmayan belgeye önerilir. */
  const lastAuthor = useRef('');
  /** Pencere açıkken bırakılan dosyayı kapak olarak alan işlev. */
  const coverDrop = useRef<((path: string) => void) | null>(null);

  const close = useCallback(
    (left?: Choice) => {
      if (info && left) kept.current.set(info.path, { ...left, info });
      setInfo(null);
    },
    [info],
  );

  const submit = useCallback(
    (choice: Choice, suggestedAuthor: string) => {
      const { draft } = choice;
      const target = info?.targets.find((t) => t.format === 'epub');
      if (!info || !target) return;
      kept.current.set(info.path, { ...choice, info });
      lastAuthor.current = draft.author.trim();
      const author = authorToRemember(draft.author, suggestedAuthor);
      if (author !== undefined && author !== settings.ebookAuthor) void save((s) => ({ ...s, ebookAuthor: author }));
      createEbook(info.path, target, toOptions(draft));
      setInfo(null);
    },
    [info, settings.ebookAuthor, save, createEbook],
  );

  /** "EPUB" düğmeleri ve profil için: pencerenin bu dosyada bırakıldığı hâl. */
  const optionsFor = (path: string) => {
    const k = kept.current.get(path);
    return k && chosenOptions(k, !items.some((it) => it.info === k.info));
  };
  const isSet = (path: string) => {
    const k = kept.current.get(path);
    return !!k && isChosen(k);
  };

  /** Pencere açıksa bırakılan ilk dosya kapaktır; listeye eklenmez. */
  const takeDrop = useCallback((paths: string[]) => {
    if (!coverDrop.current) return false;
    if (paths[0]) coverDrop.current(paths[0]);
    return true;
  }, []);

  return {
    info,
    open: setInfo,
    optionsFor,
    isSet,
    takeDrop,
    dialog: {
      kept: info ? kept.current.get(info.path) : undefined,
      outDir: resolveOutDir(settings),
      author: settings.ebookAuthor,
      lastAuthor: lastAuthor.current,
      coverDrop,
      onClose: close,
      onCreate: submit,
    },
  };
}
