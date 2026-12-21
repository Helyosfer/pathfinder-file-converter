import { useCallback, useEffect, useRef, useState } from 'react';
import i18n from '../../i18n';
import { api, type Settings } from '../../lib/ipc';
import { defaultSettings, needsFirstRun } from './settings';

/**
 * Ayarlar: açılışta arka uçtan okunur, her değişiklik hemen kaydedilir. Ekran beklemesin diye yeni
 * değer önce arayüze yazılır; arka ucun döndürdüğü (doğrulanmış) değer, ondan sonra başka bir
 * değişiklik yapılmadıysa kullanılır.
 */
export function useSettings() {
  const [settings, setSettings] = useState<Settings>(defaultSettings);
  const [loaded, setLoaded] = useState(false);
  const [firstRun, setFirstRun] = useState(false);
  const ref = useRef(settings);
  const seq = useRef(0);

  useEffect(() => {
    let gone = false;
    api
      .getSettings()
      .then((s) => {
        if (gone) return;
        ref.current = s;
        setSettings(s);
        setFirstRun(needsFirstRun(s));
        if (s.language) void i18n.changeLanguage(s.language);
      })
      // Ayarlar okunamadıysa (ör. eski arka uç) varsayılanlarla devam edilir; karşılama ekranı
      // kayıt da yapılamayacağı için gösterilmez.
      .catch(() => {})
      .finally(() => !gone && setLoaded(true));
    return () => {
      gone = true;
    };
  }, []);

  const save = useCallback((change: Settings | ((s: Settings) => Settings)) => {
    const next = typeof change === 'function' ? change(ref.current) : change;
    ref.current = next;
    setSettings(next);
    if (next.language && next.language !== i18n.language) void i18n.changeLanguage(next.language);
    const mine = ++seq.current;
    return api
      .saveSettings(next)
      .then((saved) => {
        if (mine === seq.current) {
          ref.current = saved;
          setSettings(saved);
        }
        return saved;
      })
      .catch(() => next);
  }, []);

  const finishFirstRun = useCallback(
    (s: Settings) => {
      setFirstRun(false);
      return save(s);
    },
    [save],
  );

  return { settings, loaded, firstRun, save, finishFirstRun };
}

export type SettingsApi = ReturnType<typeof useSettings>;
