import { useCallback, useEffect, useMemo, useReducer, useRef } from 'react';
import { api, type EbookOptions, type Format, type JobEvent, type Kind, type Profile, type Suggestion } from '../../lib/ipc';
import {
  canCompress,
  inTab,
  type Tab,
  compressTask,
  isBusy,
  isPending,
  profilePlan,
  reducer,
  startedIds,
  type Item,
  type Outcome,
  type Task,
} from './store';

/** Dosya için seçilmiş e-kitap ayarları, varsa. */
type Books = (path: string) => EbookOptions | undefined;

let seq = 0;
const newId = () => `job-${Date.now().toString(36)}-${(seq++).toString(36)}`;

/**
 * Dosya listesi ve işler. `outDir`: her yeni işin kayıt yeri (`null` = kaynağın yanı). `limit`:
 * arka ucun aynı anda çalıştırdığı iş sayısı (ayarlardaki `perf.jobs`); hangi işin sırada, hangisinin
 * çalışıyor olduğunu kestirmek için.
 */
export function useConverter(outDir: string | null, limit = 1) {
  const [items, dispatch] = useReducer(reducer, [] as Item[]);
  const started = useMemo(() => startedIds(items, limit), [items, limit]);
  useEffect(() => {
    const fresh = items.filter((it) => started.has(it.id) && isBusy(it.job) && it.job.beganAt === undefined);
    if (fresh.length > 0) dispatch({ type: 'began', ids: fresh.map((it) => it.id), at: Date.now() });
  }, [items, started]);
  const itemsRef = useRef(items);
  const outRef = useRef(outDir);
  useEffect(() => {
    itemsRef.current = items;
    outRef.current = outDir;
  }, [items, outDir]);

  const addPaths = useCallback(async (paths: string[]) => {
    if (paths.length === 0) return [];
    const infos = await api.inspect(paths);
    dispatch({ type: 'add', infos, ids: infos.map(() => newId()) });
    return infos;
  }, []);

  const run = useCallback((path: string, task: Task) => {
    const id = newId();
    dispatch({ type: 'start', path, id, task, at: Date.now() });
    const onProgress = (progress: number) => dispatch({ type: 'progress', id, progress, at: Date.now() });
    const onEvent = (e: JobEvent) => (e === 'gpuWaiting' ? dispatch({ type: 'gpuWaiting', id }) : onProgress(e));
    const out = outRef.current;
    const job: Promise<Outcome> =
      task.op === 'convert'
        ? task.ebook
          ? api.createEbook(id, path, task.ebook, out, onEvent)
          : api.convert(id, path, task.target.format, out, onEvent)
        : task.op === 'pages'
          ? api.pdfSave(id, task.sources, task.stamps, task.pages, task.mode, out, onProgress)
          : api
              .compress(id, path, task.maxBytes, task.to, out, onProgress)
              .then((r) => ({ files: [r.file], dir: null, compress: r }));
    job
      .then((result) => dispatch({ type: 'done', id, result }))
      .catch((e: unknown) => {
        const error = typeof e === 'string' ? e : 'internal';
        dispatch(error === 'cancelled' ? { type: 'cancelled', id } : { type: 'failed', id, error });
      });
  }, []);

  const createEbook = useCallback(
    (path: string, target: Suggestion, ebook: EbookOptions) => run(path, { op: 'convert', target, ebook }),
    [run],
  );
  const convert = useCallback(
    (path: string, target: Suggestion, books: Books) => {
      const ebook = target.format === 'epub' ? books(path) : undefined;
      if (ebook) createEbook(path, target, ebook);
      else run(path, { op: 'convert', target });
    },
    [run, createEbook],
  );

  /** Türdeki boştaki bütün dosyaları aynı hedefe dönüştürür. */
  const convertAll = useCallback(
    (kind: Kind, target: Suggestion, tab: Tab, books: Books) => {
      for (const it of inTab(itemsRef.current, tab)) {
        if (it.info.kind !== kind || !isPending(it)) continue;
        const own = it.info.targets.find((t) => t.format === target.format);
        if (own) convert(it.info.path, own, books);
      }
    },
    [convert],
  );

  const compress = useCallback(
    (path: string, maxBytes: number, to: Format | null = null) => {
      const it = itemsRef.current.find((i) => i.info.path === path);
      if (it) run(path, compressTask(it.info, maxBytes, to));
    },
    [run],
  );

  /** Boştaki bütün resimleri aynı sınıra küçültür. */
  /** Bir türün (resim ya da PDF) boştaki bütün dosyalarını küçültür. */
  const compressAll = useCallback(
    (maxBytes: number, kind: Kind, tab: Tab) => {
      for (const it of inTab(itemsRef.current, tab))
        if (it.info.kind === kind && canCompress(it)) run(it.info.path, compressTask(it.info, maxBytes));
    },
    [run],
  );

  const applyProfile = useCallback(
    (profile: Profile, tab: Tab, books: Books) => {
      for (const { path, task } of profilePlan(inTab(itemsRef.current, tab), profile)) {
        if (task.op === 'convert') convert(path, task.target, books);
        else run(path, task);
      }
    },
    [run, convert],
  );

  const cancel = useCallback((id: string) => {
    // Sırada bekleyen iş arka uçta henüz başlamamış olabilir; arayüz hemen iptal gösterir,
    // arka uçtan gelecek geç sonuç `isBusy` denetimiyle yok sayılır.
    dispatch({ type: 'cancelled', id });
    void api.cancel(id);
  }, []);

  /** Verilen dosyalardaki süren bütün işleri iptal eder. */
  const cancelMany = useCallback(
    (paths: string[]) => {
      const want = new Set(paths);
      for (const it of itemsRef.current) if (want.has(it.info.path) && isBusy(it.job)) cancel(it.id);
    },
    [cancel],
  );

  const retry = useCallback((path: string, task: Task) => run(path, task), [run]);
  const reset = useCallback((path: string) => dispatch({ type: 'reset', path }), []);
  const remove = useCallback((path: string) => dispatch({ type: 'remove', path }), []);
  const clearFinished = useCallback((tab: Tab) => dispatch({ type: 'clearFinished', tab }), []);

  return {
    items,
    started,
    addPaths,
    convert,
    createEbook,
    convertAll,
    compress,
    compressAll,
    applyProfile,
    retry,
    cancel,
    cancelMany,
    reset,
    remove,
    clearFinished,
  };
}

export type Converter = ReturnType<typeof useConverter>;
