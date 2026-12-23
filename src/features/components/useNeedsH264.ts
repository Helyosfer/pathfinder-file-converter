import { useCallback, useEffect, useRef, useState } from 'react';
import { isBusy, type Item, type Task } from '../convert/store';

/** `needsH264` ile biten satır (bileşen yok ya da kapalı). */
export const needsH264 = (it: Item): it is Item & { job: { state: 'failed'; task: Task; error: 'needsH264' } } =>
  it.job.state === 'failed' && it.job.error === 'needsH264';

/**
 * Dönüşümde `needsH264` penceresinin durumu. Toplu işte tek pencere: pencere kapanınca o ana kadar
 * başlamış bütün işler "görülmüş" sayılır, onların sonradan gelen `needsH264`'ü pencereyi yeniden
 * açmaz; kişinin yeni başlattığı bir dönüşüm açar.
 *
 * `resolve` (bileşen kuruldu ya da açıldı): `needsH264` ile bitmiş satırlar aynı hedefle yeniden
 * kuyruğa girer; o sırada hâlâ süren işler de `needsH264` ile biterse kendiliğinden yeniden denenir.
 * İptal edilen, kaldırılan ya da baştan başlatılan satırlar yeniden başlatılmaz.
 */
export function useNeedsH264(items: Item[], retry: (path: string, task: Task) => void) {
  const [seen, setSeen] = useState<ReadonlySet<string>>(() => new Set());
  const [open, setOpen] = useState(false);
  const later = useRef(new Set<string>());
  // Pencere indirme bitince (eşzamansız) çağırır: o anki satırlarla çalışılsın.
  const current = useRef(items);
  useEffect(() => {
    current.current = items;
  }, [items]);
  const fresh = items.some((it) => needsH264(it) && !seen.has(it.id) && !later.current.has(it.id));

  useEffect(() => {
    if (fresh && !open) setOpen(true);
  }, [fresh, open]);

  // Kurulumdan önce başlamış işler: `needsH264` ile biterse yeniden dene, başka biçimde biterse bırak.
  useEffect(() => {
    for (const it of items) {
      if (!later.current.has(it.id) || isBusy(it.job)) continue;
      later.current.delete(it.id);
      if (needsH264(it)) retry(it.info.path, it.job.task);
    }
  }, [items, retry]);

  const settle = useCallback(() => {
    const all = current.current;
    setSeen((prev) => {
      const next = new Set(prev);
      for (const it of all) if (isBusy(it.job) || needsH264(it)) next.add(it.id);
      return next;
    });
    setOpen(false);
  }, []);

  /** Vazgeç / Diğer biçimler / Escape: satırlar hatasıyla kalır. */
  const dismiss = settle;

  /** Bileşen artık kullanılabilir: bekleyen satırları yeniden kuyruğa al. */
  const resolve = useCallback(() => {
    const all = current.current;
    settle();
    for (const it of all) {
      if (needsH264(it)) retry(it.info.path, it.job.task);
      else if (isBusy(it.job)) later.current.add(it.id);
    }
  }, [retry, settle]);

  return { open, dismiss, resolve };
}
