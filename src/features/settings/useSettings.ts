import { useCallback, useEffect, useRef, useState } from 'react';
import i18n from '../../i18n';
import { api, type Settings } from '../../lib/ipc';
import { defaultSettings, needsFirstRun } from './settings';

/** Değişiklikler hemen gösterilir, arka uca istenme sırasıyla yazılır. */
export function useSettings() {
  const [settings, setSettings] = useState<Settings>(defaultSettings);
  const [loaded, setLoaded] = useState(false);
  const [firstRun, setFirstRun] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const draft = useRef(settings);
  const confirmed = useRef(settings);
  const initialLanguage = useRef(i18n.language);
  const queue = useRef(Promise.resolve(true));
  const seq = useRef(0);

  const show = useCallback((s: Settings, keepLanguage = false) => {
    draft.current = s;
    setSettings(s);
    if (keepLanguage) return;
    const language = s.language ?? initialLanguage.current;
    if (language !== i18n.language) void i18n.changeLanguage(language);
  }, []);

  useEffect(() => {
    let gone = false;
    api
      .getSettings()
      .then((s) => {
        if (gone) return;
        confirmed.current = s;
        show(s);
        setFirstRun(needsFirstRun(s));
      })
      // Ayarlar okunamadıysa (ör. eski arka uç) varsayılanlarla devam edilir; karşılama ekranı
      // kayıt da yapılamayacağı için gösterilmez.
      .catch(() => {})
      .finally(() => !gone && setLoaded(true));
    return () => {
      gone = true;
    };
  }, [show]);

  const save = useCallback((change: Settings | ((s: Settings) => Settings)) => {
    // Bekleyen değişiklikler de bir sonraki kaydın içinde olmalı.
    const next = typeof change === 'function' ? change(draft.current) : change;
    show(next);
    const mine = ++seq.current;
    queue.current = queue.current.then(async () => {
      try {
        const saved = await api.saveSettings(next);
        confirmed.current = saved;
        setSaveError(null);
        if (mine === seq.current) show(saved);
        return true;
      } catch (error) {
        if (mine === seq.current) {
          // Karşılama açıkken hata ve yeniden deneme seçilen dilde kalır.
          show(confirmed.current, firstRun);
          setSaveError(error === 'readOnly' || error === 'noSpace' || error === 'write' ? error : 'internal');
        }
        return false;
      }
    });
    return queue.current;
  }, [show, firstRun]);

  const finishFirstRun = useCallback(
    async (s: Settings) => {
      // Kaydedilemese de kapanır: yazılamayan klasör ya da dolu disk uygulamayı kilitlemesin. Uyarı
      // ana ekranda görünür, varsayılan ayarlar geçerli kalır, karşılama sonraki açılışta yine gelir.
      await save(s);
      setFirstRun(false);
    },
    [save],
  );

  return { settings, loaded, firstRun, save, saveError, finishFirstRun };
}

export type SettingsApi = ReturnType<typeof useSettings>;
