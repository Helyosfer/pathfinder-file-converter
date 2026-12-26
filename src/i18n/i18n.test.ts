import { describe, expect, it } from 'vitest';
import i18n from '.';
import en from './en.json';
import tr from './tr.json';

function keys(o: Record<string, unknown>, prefix = ''): string[] {
  return Object.entries(o).flatMap(([k, v]) =>
    v && typeof v === 'object' ? keys(v as Record<string, unknown>, `${prefix}${k}.`) : [`${prefix}${k}`],
  );
}

function placeholders(s: string) {
  return [...s.matchAll(/\{\{(\w+)\}\}/g)].map((m) => m[1]).sort();
}

describe('page language', () => {
  it('follows the interface language', async () => {
    await i18n.changeLanguage('tr');
    expect(document.documentElement.lang).toBe('tr');
    await i18n.changeLanguage('en');
    expect(document.documentElement.lang).toBe('en');
  });
});

describe('i18n catalogs', () => {
  it('en.json and tr.json have exactly the same key set', () => {
    expect(keys(tr).sort()).toEqual(keys(en).sort());
  });

  it('the first screen names every kind of file that can be dropped', () => {
    for (const text of [en.drop.subtitle, tr.drop.subtitle]) {
      for (const name of ['HEIC', 'SVG', 'PDF', 'Word', 'Excel', 'PowerPoint', 'MP4', 'TS', 'MP3', 'SRT']) {
        expect(text).toContain(name);
      }
    }
  });

  it('no translation is empty', () => {
    const get = (o: unknown, k: string) => k.split('.').reduce<unknown>((v, p) => (v as Record<string, unknown>)[p], o);
    for (const k of keys(en)) {
      expect((get(en, k) as string).trim(), k).not.toBe('');
      expect((get(tr, k) as string).trim(), k).not.toBe('');
    }
  });

  it('every translation uses the same placeholders', () => {
    const get = (o: unknown, k: string) => k.split('.').reduce<unknown>((v, p) => (v as Record<string, unknown>)[p], o);
    for (const k of keys(en)) {
      expect(placeholders(get(tr, k) as string), k).toEqual(placeholders(get(en, k) as string));
    }
  });

  it('every backend error code has a message', () => {
    const codes = [
      'unknown', 'notYet', 'empty', 'notFound', 'directory', 'permission', 'io', 'path',
      'unsupported', 'read', 'decode', 'encrypted', 'tooLarge', 'highBitDepth', 'hdr', 'noAudio', 'unsupportedCodec', 'encode', 'readOnly', 'noSpace', 'memory',
      'write', 'timeout', 'crashed', 'busy', 'internal', 'alreadySmall', 'cannotReach', 'missingComponent', 'noVideo',
      'needsH264', 'h264Broken', 'gpuBusy', 'gpuLock', 'needsMediaPack', 'cover', 'changed', 'manyPages', 'animated',
      'noTimes', 'noSubtitles',
    ];
    for (const c of codes) {
      expect(en.errors, c).toHaveProperty(c);
      expect(tr.errors, c).toHaveProperty(c);
    }
  });

  it('every note about a lost part has a message', () => {
    const codes = [
      'signature', 'attachments', 'formScripts', 'conformance', 'tags', 'damaged',
      'chart', 'diagram', 'shape', 'textBox', 'nesting', 'columns', 'floatingImage', 'unsupportedImage', 'externalImage',
      'equation', 'embeddedObject', 'hiddenContent', 'trackedChanges', 'comments', 'fontSubstituted', 'conditionalFormatting',
      'formulaWithoutValue', 'sheetImage', 'missingLetters', 'speakerNotes', 'slides', 'media',
      'animation', 'subtitles', 'otherAudio', 'otherChannels', 'otherParts', 'unreadableSound', 'surround', 'songInfo', 'coverArt', 'laterParts', 'afterThirtySeconds',
      'styling', 'untimedText',
    ];
    for (const c of codes) {
      expect(en.row.note, c).toHaveProperty(c);
      expect(tr.row.note, c).toHaveProperty(c);
    }
  });
});

describe('i18n keys used in code', () => {
  // Kaynak dosyalardaki sabit `t('a.b')` anahtarlarının hepsi katalogda olmalı.
  const sources = import.meta.glob(['../**/*.tsx', '../**/*.ts', '!../**/*.test.*'], {
    query: '?raw',
    import: 'default',
    eager: true,
  }) as Record<string, string>;

  it('every literal key exists in en.json', () => {
    const known = new Set(keys(en).map((k) => k.replace(/_(one|other)$/, '')));
    const used = Object.values(sources).flatMap((src) => [...src.matchAll(/\bt\(\s*'([\w.]+)'/g)].map((m) => m[1]));
    expect(used.length).toBeGreaterThan(50);
    expect(used.filter((k) => !known.has(k))).toEqual([]);
  });
});
