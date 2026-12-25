import { describe, expect, it } from 'vitest';
import { demoPdfInfo, demoPdfSave } from './demoPdf';

const page = (source: number, page: number) => ({ source, page, rotate: 0 });

describe('sample PDFs of the browser demo', () => {
  it('has long, signed, locked and damaged documents', () => {
    const pages = (name: string) => {
      const info = demoPdfInfo(name);
      return typeof info === 'string' ? info : info.pages.length;
    };
    expect(['rapor.pdf', 'kitap.pdf', 'sifreli-dosya.pdf', 'bozuk.pdf'].map(pages)).toEqual([12, 1000, 'encrypted', 'decode']);
    expect(demoPdfInfo('imzali-belge.pdf')).toMatchObject({ signed: true });
    expect(pages('adsiz.pdf')).toBe(pages('adsiz.pdf'));
  });

  it('names the results like the real backend', () => {
    const names = ['rapor.pdf', 'imzali-belge.pdf'];
    expect(demoPdfSave(names, [page(0, 0), page(1, 0)], 'single', '/d/rapor')).toEqual({
      files: ['/d/rapor (1).pdf'],
      dir: null,
      notes: ['signature'],
    });
    expect(demoPdfSave(names, [page(0, 0), page(0, 1)], 'each', '/d/rapor')).toEqual({
      files: ['/d/rapor/rapor-01.pdf', '/d/rapor/rapor-02.pdf'],
      dir: '/d/rapor',
      notes: [],
    });
    expect(demoPdfSave(names, [page(0, 5)], 'each', '/d/rapor').dir).toBeNull();
  });
});
