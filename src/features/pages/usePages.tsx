import { useCallback, useEffect, useRef, useState } from 'react';
import type { FileInfo } from '../../lib/ipc';
import type { Converter } from '../convert/useConverter';
import type { Editor } from './model';
import { PagesDialog, type PagesHandle } from './PagesDialog';

/** Kapatılmış düzenleme. `saving`: kaydediliyor; iş bitince unutulur, yarıda kalırsa yeniden açılabilir. */
interface Kept {
  files: FileInfo[];
  editor: Editor;
  saving: boolean;
}

/** Aynı satırlar mı: listeden kaldırılıp yeniden eklenen dosya baştan başlar. */
const same = (a: FileInfo[], b: FileInfo[]) => a.length === b.length && a.every((f, i) => f === b[i]);

/**
 * Sayfa düzenleyicisinin uygulamadaki yeri: hangi dosyalarla açık olduğu ve kaydedilmeden kapatılan
 * düzenlemeler (aynı dosyalarla yeniden açılınca kaldığı yerden sürer).
 */
export function usePages(
  { items, retry, cancel }: Pick<Converter, 'items' | 'retry' | 'cancel'>,
  dropping: boolean,
  addPaths: (paths: string[]) => Promise<void>,
) {
  const [files, setFiles] = useState<FileInfo[] | null>(null);
  const kept = useRef<Kept[]>([]);
  const dialog = useRef<PagesHandle>(null);

  useEffect(() => {
    kept.current = kept.current.filter((k) => {
      const job = items.find((it) => it.info === k.files[0])?.job;
      return job && !(k.saving && job.state === 'done' && job.task.op === 'pages');
    });
  }, [items]);

  const open = (paths: string[]) => {
    const found = paths.flatMap((p) => items.find((it) => it.info.path === p)?.info ?? []);
    if (found.length > 0) setFiles(found);
  };

  /** Pencereye bırakılan dosyalar: düzenleyici açıksa listeye değil ona eklenir. */
  const drop = useCallback(
    (paths: string[]) => (dialog.current ? dialog.current.add(paths) : addPaths(paths)),
    [addPaths],
  );

  // İş, ilk dosyanın satırında görünür.
  const row = files && items.find((it) => it.info === files[0]);
  const view = files && (
    <PagesDialog
      key={files.map((f) => f.path).join('\n')}
      ref={dialog}
      files={files}
      saved={kept.current.find((k) => same(k.files, files))?.editor}
      job={row?.job}
      dropping={dropping}
      onSave={(task) => retry(files[0].path, task)}
      onCancel={() => row && cancel(row.id)}
      onClose={(left) => {
        const others = kept.current.filter((k) => !same(k.files, files));
        kept.current = left ? [...others, { files, ...left }] : others;
        setFiles(null);
      }}
    />
  );
  return { open, drop, view };
}
