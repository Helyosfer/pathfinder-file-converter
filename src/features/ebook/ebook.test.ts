import { describe, expect, it } from 'vitest';
import type { EbookLayout } from '../../lib/ipc';
import { authorToRemember, betterLayout, languageOptions, pictureUrl, stem, toOptions, type Draft } from './ebook';

const draft = (over: Partial<Draft> = {}): Draft => ({
  title: 'Ad',
  author: 'Yazar',
  language: 'tr-TR',
  cover: null,
  chapters: 'auto',
  ...over,
});

describe('ebook form', () => {
  it('leaves empty fields to the document', () => {
    expect(toOptions(draft())).toEqual({ title: 'Ad', author: 'Yazar', language: 'tr-TR', cover: null, chapters: 'auto' });
    expect(toOptions(draft({ title: '  ', author: '\n', language: 'und', chapters: 'single' }))).toEqual({
      title: null,
      author: null,
      language: null,
      cover: null,
      chapters: 'single',
    });
  });

  it('remembers the author, and that a suggested one was removed', () => {
    expect(authorToRemember(' Gece Kalemi ', '')).toBe('Gece Kalemi');
    expect(authorToRemember('Gece Kalemi', 'Ayşe Öz')).toBe('Gece Kalemi');
    // Öneriye dokunulmadı: hatırlanan değişmez, sonraki belge kendi yazarıyla gelir.
    expect(authorToRemember('Ayşe Öz', 'Ayşe Öz ')).toBeUndefined();
    // Önerilen ad silindi: bir daha önerilmesin.
    expect(authorToRemember('  ', 'Ayşe Öz')).toBe('');
    // Hiç ad yoktu: hatırlanan değişmez.
    expect(authorToRemember('', '')).toBeUndefined();
  });

  it('drops only the extension from the file name', () => {
    expect(stem('gece.treni.docx')).toBe('gece.treni');
    expect(stem('hikaye')).toBe('hikaye');
    expect(stem('.docx')).toBe('.docx');
  });

  it('turns picture bytes into an address, also when they are many', () => {
    expect(pictureUrl([255, 216, 255])).toBe('data:image/jpeg;base64,/9j/');
    const many = Array.from({ length: 40_000 }, (_, i) => i % 256);
    expect(atob(pictureUrl(many).split(',')[1]).length).toBe(40_000);
  });
});

describe('chapter layouts', () => {
  const found = (auto: number, topHeading: number, everyHeading: number, pageBreaks: number) =>
    Object.fromEntries(
      Object.entries({ auto, topHeading, everyHeading, pageBreaks, single: 0 }).map(([l, count]) => [l, { count, items: [] }]),
    ) as unknown as Record<EbookLayout, { count: number; items: [] }>;

  it('points to a layout that finds chapters when the chosen one does not', () => {
    // Yalnız kitabın adı başlık yapılmış.
    expect(betterLayout('auto', found(1, 1, 13, 4))).toBe('everyHeading');
    expect(betterLayout('auto', found(0, 0, 0, 4))).toBe('pageBreaks');
    expect(betterLayout('pageBreaks', found(12, 12, 12, 0))).toBe('topHeading');
    expect(betterLayout('auto', found(2, 2, 13, 4))).toBeNull();
    expect(betterLayout('auto', found(1, 1, 1, 0))).toBeNull();
    // Kişi bilerek bölmüyor.
    expect(betterLayout('single', found(12, 12, 12, 4))).toBeNull();
  });
});

describe('book languages', () => {
  const values = (own: string, ui = 'tr') => languageOptions(own, ui).map((o) => o.value);

  it("keeps the document's own code and lists each language once", () => {
    const list = values('tr-TR');
    expect(list.slice(0, 2)).toEqual(['tr-TR', 'en']);
    expect(list).not.toContain('tr');
    expect(new Set(list).size).toBe(list.length);
    expect(languageOptions('tr-TR', 'tr')[0].label).toBe('Türkçe');
    expect(languageOptions('tr-TR', 'en')[0].label).toBe('Turkish');
  });

  it('adds a language that is not on the list and says when it is unknown', () => {
    expect(values('hu-HU')).toContain('hu-HU');
    expect(languageOptions('hu-HU', 'tr').find((o) => o.value === 'hu-HU')!.label).toBe('Macarca');
    expect(languageOptions('und', 'tr')[0]).toEqual({ value: 'und', label: null });
    expect(values('tr')).not.toContain('und');
    // Tanınmayan kod pencereyi düşürmez.
    expect(values('x-klingon', 'en')).toContain('x-klingon');
  });

  it('sorts the rest by name in the interface language', () => {
    const names = languageOptions('tr', 'tr').slice(2).map((o) => o.label!);
    expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b, 'tr')));
  });
});
