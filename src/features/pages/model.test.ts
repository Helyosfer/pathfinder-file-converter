import { describe, expect, it } from 'vitest';
import type { PdfInfo } from '../../lib/ipc';
import { isLoading, newEditor, pagesLeft, reducer, request, signedFiles, type Action, type Editor } from './model';

const info = (pages: number, signed = false, stamp = 's1'): PdfInfo => ({
  pages: Array.from({ length: pages }, (_, thumb) => ({ width: 595, height: 842, thumb })),
  signed,
  stamp,
});
const file = (name: string) => ({ path: `/d/${name}.pdf`, name: `${name}.pdf` });
const run = (e: Editor, ...actions: Action[]) => actions.reduce(reducer, e);
/** `a1 b2>90` gibi: dosya harfi, sayfa numarası, dönüş. */
const show = (e: Editor) =>
  e.pages.map((p) => `${'abcdef'[p.file]}${p.page + 1}${p.turn ? `>${p.turn}` : ''}`).join(' ');
const chosen = (e: Editor) =>
  e.pages.filter((p) => e.selected.has(p.key)).map((p) => `${'abcdef'[p.file]}${p.page + 1}`).join(' ');

/** Tek dosya, `n` sayfa. */
const one = (n: number) => run(newEditor([file('a')]), { type: 'loaded', file: 0, info: info(n), added: false });
/** Sıradaki `n`. sayfayı (1'den) seçer. */
const pick = (e: Editor, n: number, how: 'only' | 'toggle' | 'range' = 'only') =>
  run(e, { type: 'pick', key: e.pages[n - 1].key, how });

describe('loading files', () => {
  it('lists pages in file order, whatever file is read first', () => {
    const e = newEditor([file('a'), file('b'), file('c')]);
    expect(isLoading(e)).toBe(true);
    const done = run(
      e,
      { type: 'loaded', file: 2, info: info(1), added: false },
      { type: 'loaded', file: 0, info: info(2), added: false },
      { type: 'failed', file: 1, error: 'encrypted' },
    );
    expect(show(done)).toBe('a1 a2 c1');
    expect(isLoading(done)).toBe(false);
    expect(done.files[1].error).toBe('encrypted');
    expect(done.past).toEqual([]);
  });

  it('adds later files at the end, selected, and undoes that in one step', () => {
    let e = run(one(2), { type: 'add', files: [file('b')] }, { type: 'loaded', file: 1, info: info(2), added: true });
    expect(show(e)).toBe('a1 a2 b1 b2');
    expect(chosen(e)).toBe('b1 b2');
    e = run(e, { type: 'undo' });
    expect(show(e)).toBe('a1 a2');
    expect(pagesLeft(e)).toEqual([2, 0]);
    expect(show(run(e, { type: 'redo' }))).toBe('a1 a2 b1 b2');
  });

  it('keeps the pages of a file that finished loading after an edit when the edit is undone', () => {
    let e = newEditor([file('a'), file('b')]);
    e = run(e, { type: 'loaded', file: 0, info: info(2), added: false });
    e = run(pick(e, 1), { type: 'remove' }, { type: 'loaded', file: 1, info: info(1), added: false });
    expect(show(e)).toBe('a2 b1');
    expect(show(run(e, { type: 'undo' }))).toBe('a1 a2 b1');
  });

  it('goes on with an edit when a file is read again and is the same', () => {
    const e = run(pick(one(3), 2), { type: 'remove' });
    const again = run(e, { type: 'failed', file: 0, error: 'io' }, { type: 'loaded', file: 0, info: info(3), added: false });
    expect(show(again)).toBe('a1 a3');
    expect(show(run(again, { type: 'undo' }))).toBe('a1 a2 a3');
    expect(again.files[0]).toMatchObject({ changed: false });
    expect(again.files[0].error).toBeUndefined();
  });

  it('starts afresh with the pages of a file that has changed, and leaves the other files alone', () => {
    let e = newEditor([file('a'), file('b')]);
    e = run(e, { type: 'loaded', file: 0, info: info(3), added: false }, { type: 'loaded', file: 1, info: info(2), added: false });
    e = run(pick(e, 2), { type: 'remove' }, { type: 'pickFile', file: 1 }, { type: 'turn', by: 90 });
    expect(show(e)).toBe('a1 a3 b1>90 b2>90');
    const again = run(e, { type: 'loaded', file: 0, info: info(4, false, 's2'), added: false }, { type: 'loaded', file: 1, info: info(2), added: false });
    expect(show(again)).toBe('a1 a2 a3 a4 b1>90 b2>90');
    expect(again.files.map((f) => f.changed)).toEqual([true, false]);
    // Geri alınca eski dosyanın sayfa numaraları dönmesin.
    expect([again.past, again.future, again.selected.size]).toEqual([[], [], 0]);
    expect(new Set(again.pages.map((p) => p.key)).size).toBe(6);
    expect(request(again, 'all').stamps).toEqual(['s2', 's1']);
  });

  it('gives every page its own key', () => {
    const e = run(one(3), { type: 'add', files: [file('a')] }, { type: 'loaded', file: 1, info: info(3), added: true });
    expect(new Set(e.pages.map((p) => p.key)).size).toBe(6);
  });
});

describe('selecting', () => {
  it('picks one, toggles, and extends from the anchor', () => {
    let e = pick(one(6), 2);
    expect(chosen(e)).toBe('a2');
    e = pick(e, 4, 'toggle');
    expect(chosen(e)).toBe('a2 a4');
    e = pick(e, 6, 'range');
    expect(chosen(e)).toBe('a4 a5 a6');
    e = pick(e, 3, 'range');
    expect(chosen(e)).toBe('a3 a4');
    expect(chosen(pick(e, 4, 'toggle'))).toBe('a3');
  });

  it('moves with the arrow keys, stops at the ends and extends with Shift', () => {
    let e = run(one(4), { type: 'go', to: -3, how: 'only' });
    expect(chosen(e)).toBe('a1');
    e = run(e, { type: 'go', to: 1, how: 'range' }, { type: 'go', to: 2, how: 'range' });
    expect(chosen(e)).toBe('a1 a2 a3');
    expect(chosen(run(e, { type: 'go', to: 99, how: 'only' }))).toBe('a4');
  });

  it('selects all, nothing, or the pages of one file', () => {
    const e = run(one(2), { type: 'add', files: [file('b')] }, { type: 'loaded', file: 1, info: info(2), added: true });
    expect(chosen(run(e, { type: 'all' }))).toBe('a1 a2 b1 b2');
    expect(chosen(run(e, { type: 'none' }))).toBe('');
    expect(chosen(run(e, { type: 'pickFile', file: 0 }))).toBe('a1 a2');
  });

  it('is not an undoable step', () => {
    const e = run(pick(one(3), 1), { type: 'all' }, { type: 'none' }, { type: 'go', to: 2, how: 'only' });
    expect(e.past).toEqual([]);
  });
});

describe('editing', () => {
  it('drops selected pages together, in their order', () => {
    let e = pick(pick(one(6), 5), 2, 'toggle');
    e = run(e, { type: 'drop', to: 0 });
    expect(show(e)).toBe('a2 a5 a1 a3 a4 a6');
    expect(show(run(e, { type: 'drop', to: 6 }))).toBe('a1 a3 a4 a6 a2 a5');
    // Kendi yerine bırakmak bir adım sayılmaz.
    expect(run(e, { type: 'drop', to: 1 })).toBe(e);
  });

  it('nudges selected pages without letting them overtake each other', () => {
    let e = pick(pick(one(5), 1), 3, 'toggle');
    e = run(e, { type: 'nudge', by: -1 });
    expect(show(e)).toBe('a1 a3 a2 a4 a5');
    expect(run(e, { type: 'nudge', by: -1 })).toBe(e);
    e = run(e, { type: 'nudge', by: 2 });
    expect(show(e)).toBe('a2 a4 a1 a3 a5');
    // Bir satır aşağı: yer kalmayınca sona dayanır.
    expect(show(run(e, { type: 'nudge', by: 6 }))).toBe('a2 a4 a5 a1 a3');
  });

  it('turns only the selected pages and wraps around', () => {
    let e = run(pick(one(2), 2), { type: 'turn', by: 90 });
    expect(show(e)).toBe('a1 a2>90');
    e = run(e, { type: 'turn', by: -90 }, { type: 'turn', by: -90 });
    expect(show(e)).toBe('a1 a2>270');
    expect(run(run(e, { type: 'none' }), { type: 'turn', by: 90 }).pages).toBe(e.pages);
  });

  it('removes pages and leaves the cursor where they were', () => {
    let e = run(pick(pick(one(5), 2), 3, 'range'), { type: 'remove' });
    expect(show(e)).toBe('a1 a4 a5');
    expect(e.pages.findIndex((p) => p.key === e.active)).toBe(1);
    expect(chosen(e)).toBe('');
    e = run(e, { type: 'all' }, { type: 'remove' });
    expect([show(e), e.active]).toEqual(['', null]);
    e = run(e, { type: 'undo' });
    expect([show(e), chosen(e)]).toEqual(['a1 a4 a5', 'a1 a4 a5']);
  });

  it('undoes and redoes back to exactly the same lists', () => {
    // Rastgele işler: her adımın listesi saklanır, geri ve ileri giderken aynısı gelmeli.
    let seed = 7;
    const rnd = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    let e = one(12);
    const seen = [show(e)];
    for (let i = 0; i < 300; i += 1) {
      e = pick(e, 1 + rnd(e.pages.length), rnd(3) ? 'only' : 'toggle');
      const before = e;
      const actions: Action[] = [
        { type: 'drop', to: rnd(e.pages.length + 1) },
        { type: 'nudge', by: rnd(9) - 4 },
        { type: 'turn', by: rnd(2) ? 90 : -90 },
      ];
      e = run(e, actions[rnd(3)]);
      expect([...e.pages.map((p) => p.key)].sort((a, b) => a - b)).toEqual(before.pages.map((p) => p.key).sort((a, b) => a - b));
      if (e.pages !== before.pages) seen.push(show(e));
    }
    // Geçmiş sınırlıdır.
    expect(e.past.length).toBe(200);
    const kept = seen.slice(-201);
    for (let i = 199; i >= 0; i -= 1) {
      e = run(e, { type: 'undo' });
      expect(show(e)).toBe(kept[i]);
    }
    expect(run(e, { type: 'undo' })).toBe(e);
    for (let i = 1; i <= 200; i += 1) {
      e = run(e, { type: 'redo' });
      expect(show(e)).toBe(kept[i]);
    }
    expect(run(e, { type: 'redo' })).toBe(e);
  });

  it('forgets the undone steps after a new edit', () => {
    let e = run(pick(one(3), 1), { type: 'turn', by: 90 }, { type: 'undo' });
    expect(e.future).toHaveLength(1);
    e = run(pick(e, 2), { type: 'remove' });
    expect(e.future).toEqual([]);
  });
});

describe('what is sent to the backend', () => {
  const three = run(
    newEditor([file('a'), file('b'), file('c')]),
    { type: 'loaded', file: 0, info: info(2), added: false },
    { type: 'loaded', file: 1, info: info(2, true), added: false },
    { type: 'loaded', file: 2, info: info(1), added: false },
  );

  it('sends the pages in order with their own turn', () => {
    const e = run(pick(three, 5), { type: 'turn', by: -90 }, { type: 'drop', to: 0 });
    expect(request(e, 'all')).toEqual({
      sources: ['/d/a.pdf', '/d/b.pdf', '/d/c.pdf'],
      stamps: ['s1', 's1', 's1'],
      pages: [
        { source: 2, page: 0, rotate: 270 },
        { source: 0, page: 0, rotate: 0 },
        { source: 0, page: 1, rotate: 0 },
        { source: 1, page: 0, rotate: 0 },
        { source: 1, page: 1, rotate: 0 },
      ],
    });
  });

  it('keeps the first file first even without its pages: the output takes its name', () => {
    const e = run(three, { type: 'pickFile', file: 0 }, { type: 'remove' }, { type: 'pickFile', file: 2 });
    expect(request(e, 'selected')).toEqual({ sources: ['/d/a.pdf', '/d/c.pdf'], stamps: ['s1', 's1'], pages: [{ source: 1, page: 0, rotate: 0 }] });
  });

  it('warns about a signature only while pages of that file are left', () => {
    expect(signedFiles(three).map((f) => f.name)).toEqual(['b.pdf']);
    expect(signedFiles(run(three, { type: 'pickFile', file: 1 }, { type: 'remove' }))).toEqual([]);
  });
});
