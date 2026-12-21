import { useEffect, useRef, useState, type ReactNode } from 'react';
import { api, type FileInfo } from '../../lib/ipc';

// Tek sıra. Görünümden çıkan dosyalar işlem başlamadan sıradan düşer.
let queue = Promise.resolve();

export function Thumbnail({ enabled, info, children }: { enabled: boolean; info: FileInfo; children: ReactNode }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [src, setSrc] = useState<string>();
  const eligible = enabled && !info.error && (info.kind === 'image' || info.kind === 'video');
  useEffect(() => {
    setSrc(undefined);
    if (!eligible || !ref.current || typeof IntersectionObserver === 'undefined') return;
    let current = 0;
    const observer = new IntersectionObserver(([entry]) => {
      const token = ++current;
      if (!entry.isIntersecting) {
        setSrc(undefined);
        return;
      }
      queue = queue.then(async () => {
        if (current !== token) return;
        const bytes = await api.thumbnail(info.path);
        if (current === token) setSrc('data:image/jpeg;base64,' + btoa(String.fromCharCode(...new Uint8Array(bytes))));
      }).catch(() => {});
    });
    observer.observe(ref.current);
    return () => { current++; observer.disconnect(); };
  }, [eligible, info.path]);
  return (
    <span ref={ref} className="shrink-0" title={info.label ?? undefined}>
      {eligible && src
        ? <img src={src} alt={info.label ?? ''} className="h-8 w-12 rounded-md object-cover" onError={() => setSrc(undefined)} />
        : children}
    </span>
  );
}
