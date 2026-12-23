import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import en from './en.json';
import tr from './tr.json';

export function detectLanguage(nav: string | undefined): 'tr' | 'en' {
  return nav?.toLowerCase().startsWith('tr') ? 'tr' : 'en';
}

/** Ekran okuyucu ve tireleme için sayfanın dili arayüz diliyle aynı kalır. */
i18n.on('languageChanged', (lng) => {
  document.documentElement.lang = lng;
});

export async function initI18n(lng: 'tr' | 'en' = detectLanguage(navigator.language)) {
  await i18n.use(initReactI18next).init({
    lng,
    fallbackLng: 'en',
    resources: { en: { translation: en }, tr: { translation: tr } },
    interpolation: { escapeValue: false },
  });
  return i18n;
}

export default i18n;
