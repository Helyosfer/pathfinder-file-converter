import { useEffect, useState } from 'react';

/** Şimdiki an (ms); `active` iken her `every` ms'de yenilenir (geçen süre, geri sayım için). */
export function useNow(active: boolean, every = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const id = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(id);
  }, [active, every]);
  return now;
}
