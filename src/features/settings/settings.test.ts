import { describe, expect, it } from 'vitest';
import formats from '../../../crates/pf-core/src/format.rs?raw';
import matrix from '../../../crates/pf-core/src/matrix.rs?raw';
import { parseMb } from '../convert/format';
import { defaultSettings, jobsFor, KINDS, needsFirstRun, PROFILE_TARGETS, resolveOutDir, shortPath } from './settings';

describe('settings', () => {
  it('jobs per level follow the contract formula', () => {
    expect([1, 2, 4, 8, 16].map((c) => jobsFor('low', c))).toEqual([1, 1, 1, 1, 1]);
    expect([1, 2, 4, 8, 16].map((c) => jobsFor('medium', c))).toEqual([1, 1, 2, 4, 4]);
    expect([1, 2, 4, 8, 16].map((c) => jobsFor('high', c))).toEqual([1, 1, 3, 7, 8]);
  });

  it('first run until a language is chosen and performance configured', () => {
    const s = defaultSettings();
    expect(needsFirstRun(s)).toBe(true);
    expect(needsFirstRun({ ...s, language: 'tr' })).toBe(true);
    expect(needsFirstRun({ ...s, language: 'tr', perf: { ...s.perf, configured: true } })).toBe(false);
  });

  it('output folder: active profile, then settings, then next to the source', () => {
    const s = defaultSettings();
    const p = { id: 'p', name: 'P', targets: {}, maxBytes: null, outputDir: '/profile' };
    expect(resolveOutDir(s)).toBeNull();
    expect(resolveOutDir({ ...s, outputDir: '/out' })).toBe('/out');
    expect(resolveOutDir({ ...s, outputDir: '/out', profiles: [p] })).toBe('/out');
    expect(resolveOutDir({ ...s, outputDir: '/out', profiles: [p], activeProfile: 'p' })).toBe('/profile');
    expect(resolveOutDir({ ...s, outputDir: '/out', profiles: [{ ...p, outputDir: null }], activeProfile: 'p' })).toBe('/out');
    expect(resolveOutDir({ ...s, activeProfile: 'gone' })).toBeNull();
  });

  it('offers in profiles only what some file of that kind can be converted to', () => {
    const kinds = [...formats.matchAll(/^ +([\w |]+) => Kind::(\w+),$/gm)].map(([, names, kind]) => ({ names: names.split(' | '), kind: kind.toLowerCase() }));
    const targets = (kind: string) =>
      [...matrix.matchAll(/\(\s*(\w+),\s*&\[([^\]]+)\]/g)]
        .filter(([, from]) => kinds.find((k) => k.names.includes(from))?.kind === kind)
        .flatMap(([, , row]) => [...row.matchAll(/\((\w+), \d+\)/g)].map(([, to]) => to.toLowerCase()));
    for (const kind of KINDS) expect(targets(kind), kind).toEqual(expect.arrayContaining(PROFILE_TARGETS[kind]));
  });

  it('shortens long folder paths', () => {
    expect(shortPath('/example/files/Pictures/Out')).toBe('…/Pictures/Out');
    expect(shortPath('/out')).toBe('/out');
    expect(shortPath('C:\\Users\\Example\\Pictures')).toBe('…\\Example\\Pictures');
  });
});

describe('parseMb', () => {
  it('accepts decimals with a dot or comma', () => {
    expect(parseMb('2')).toBe(2_000_000);
    expect(parseMb(' 1,5 ')).toBe(1_500_000);
    expect(parseMb('0.25')).toBe(250_000);
  });

  it('rejects anything else', () => {
    for (const s of ['', 'abc', '-1', '0', '1e3', '2 MB', '100000', '1,2,3']) expect(parseMb(s), s).toBeNull();
  });
});
