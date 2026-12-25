import type { EbookChapters, EbookLayout, EbookOptions } from '../../lib/ipc';

export const LAYOUTS: EbookLayout[] = ['auto', 'topHeading', 'everyHeading', 'pageBreaks', 'single'];

/** Seçilen biçim bölüm bulamıyorsa (ya da yalnız kitabın adını buluyorsa) bulan bir başkası. */
export function betterLayout(value: EbookLayout, found: Record<EbookLayout, EbookChapters>): EbookLayout | null {
  if (value === 'single' || found[value].count > 1) return null;
  return (['topHeading', 'everyHeading', 'pageBreaks'] as const).find((l) => found[l].count > 1) ?? null;
}

/** Penceredeki form. Boş metin: "belge belirlesin". */
export interface Draft {
  title: string;
  author: string;
  /** Dil kodu; `und`: bilinmiyor. */
  language: string;
  cover: string | null;
  chapters: EbookLayout;
}

/** Hiçbir şey seçilmemiş form. */
export const UNTOUCHED: Draft = { title: '', author: '', language: 'und', cover: null, chapters: 'auto' };

/** Pencerede bırakılan form. */
export interface Choice {
  draft: Draft;
  /** Elle değiştirilen alanlar; ötekiler belgenin önerisidir ve onunla birlikte değişir. */
  typed: ReadonlySet<keyof Draft>;
}

export const isChosen = (c: Choice) => c.typed.size > 0 || !!c.draft.cover;

/** Kişinin kendi seçtikleri. */
export const chosenFields = ({ draft, typed }: Choice): Partial<Draft> => ({
  cover: draft.cover,
  ...Object.fromEntries([...typed].map((k) => [k, draft[k]])),
});

/**
 * Pencere açılmadan yapılan kitabın ayarları: seçilenler. Dokunulmayan adı ve dili belge belirler;
 * dokunulmayan yazar, pencerede görüldüğü için kalır. `added`: dosya sonradan yeniden eklendi, yazarı
 * değişmiş olabilir.
 */
export const chosenOptions = (c: Choice, added: boolean): EbookOptions =>
  toOptions({ ...UNTOUCHED, author: added ? '' : c.draft.author, ...chosenFields(c) });

/** Dosya adının uzantısız hâli. */
export const stem = (name: string) => name.replace(/\.[^.]+$/, '') || name;

export function toOptions(d: Draft): EbookOptions {
  return {
    title: d.title.trim() || null,
    author: d.author.trim() || null,
    language: d.language === 'und' ? null : d.language,
    cover: d.cover,
    chapters: d.chapters,
  };
}

/**
 * Sonraki kitapta hazır gelecek yazar: yazılan ad. Önerilen ad silindiyse boş metin (o ad bir daha
 * önerilmesin). Öneriye dokunulmadıysa `undefined`: hatırlanan değişmez, başkasının belgesi kendi
 * yazarıyla gelir.
 */
export function authorToRemember(typed: string, suggested: string): string | undefined {
  const name = typed.trim();
  return name === suggested.trim() ? undefined : name;
}

/** Listede hazır duran diller; belgenin dili burada yoksa ayrıca eklenir. */
const LANGUAGES = ['tr', 'en', 'ar', 'az', 'de', 'es', 'fr', 'it', 'ku', 'nl', 'pt', 'ru'];

const primary = (code: string) => code.split('-')[0].toLowerCase();

/**
 * Dil seçenekleri, arayüz dilindeki adlarıyla. Belgenin dili kendi koduyla durur (`tr-TR`):
 * değiştirilmezse kitaba belgede yazdığı gibi geçer. `und` için ad yoktur (`null`).
 */
export function languageOptions(own: string, ui: string): { value: string; label: string | null }[] {
  let names: Intl.DisplayNames | null = null;
  try {
    names = new Intl.DisplayNames([ui], { type: 'language' });
  } catch {
    // Çok eski web görünümü: kod görünür.
  }
  const nameOf = (code: string) => {
    let name: string | undefined;
    try {
      name = names?.of(primary(code));
    } catch {
      // Tanınmayan kod.
    }
    return (name ?? code).replace(/^./u, (c) => c.toLocaleUpperCase(ui));
  };
  const codes = LANGUAGES.map((c) => (c === primary(own) ? own : c));
  if (own !== 'und' && !codes.includes(own)) codes.push(own);
  const known = codes.map((value) => ({ value, label: nameOf(value) }));
  // Arayüzün iki dili başta, ötekiler adına göre.
  const rank = (o: { value: string }) => ['tr', 'en'].indexOf(primary(o.value));
  known.sort((a, b) => {
    const [x, y] = [rank(a), rank(b)];
    if (x >= 0 || y >= 0) return (x < 0 ? 9 : x) - (y < 0 ? 9 : y);
    return a.label.localeCompare(b.label, ui);
  });
  return own === 'und' ? [{ value: 'und', label: null }, ...known] : known;
}

/** JPEG baytlarını `<img>` adresine çevirir. */
export function pictureUrl(bytes: number[]): string {
  let raw = '';
  for (let i = 0; i < bytes.length; i += 8192) raw += String.fromCharCode(...bytes.slice(i, i + 8192));
  return `data:image/jpeg;base64,${btoa(raw)}`;
}
