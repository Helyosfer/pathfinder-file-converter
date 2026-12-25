import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PdfThumb } from '../../lib/ipc';

const mocks = vi.hoisted(() => ({ pdfThumbs: vi.fn(), cancel: vi.fn() }));
vi.mock('../../lib/ipc', () => ({ api: mocks }));

import { ThumbLoader, type Want } from './thumbs';

interface Call {
  id: string;
  path: string;
  pages: number[];
  send: (t: PdfThumb) => void;
  end: () => Promise<void>;
  fail: (e: string) => Promise<void>;
}
let calls: Call[];

beforeEach(() => {
  vi.resetAllMocks();
  calls = [];
  mocks.cancel.mockResolvedValue(undefined);
  mocks.pdfThumbs.mockImplementation((id: string, path: string, pages: number[], _side: number, send: (t: PdfThumb) => void) => {
    return new Promise<void>((resolve, reject) => {
      const settle = async (f: () => void) => {
        f();
        await Promise.resolve();
        await Promise.resolve();
      };
      calls.push({ id, path, pages, send, end: () => settle(resolve), fail: (e) => settle(() => reject(e)) });
    });
  });
});

const pages = (path: string, from: number, to: number): Want[] =>
  Array.from({ length: to - from }, (_, i) => ({ path, thumb: from + i }));

/** İstekteki bütün sayfaları gönderip bitirir. */
async function finish(c: Call) {
  for (const page of c.pages) c.send({ page, src: `data:${c.path}${page}` });
  await c.end();
}

describe('thumbnail loading', () => {
  it('asks for one file at a time, in small batches', async () => {
    const loader = new ThumbLoader(200, () => {});
    loader.want([...pages('a', 0, 30), ...pages('b', 0, 2)]);
    expect(calls).toHaveLength(1);
    expect(calls[0].pages).toHaveLength(24);
    await finish(calls[0]);
    expect(calls[1].pages).toEqual([24, 25, 26, 27, 28, 29]);
    await finish(calls[1]);
    expect(calls[2]).toMatchObject({ path: 'b', pages: [0, 1] });
    await finish(calls[2]);
    expect(calls).toHaveLength(3);
    expect(loader.get({ path: 'a', thumb: 29 })).toBe('data:a29');
  });

  it('shows a page as soon as it arrives and never asks for it again', async () => {
    const changed = vi.fn();
    const loader = new ThumbLoader(200, changed);
    loader.want(pages('a', 0, 3));
    calls[0].send({ page: 1, src: 'x' });
    expect(changed).toHaveBeenCalledTimes(1);
    expect([0, 1].map((thumb) => loader.get({ path: 'a', thumb }))).toEqual([undefined, 'x']);
    await finish(calls[0]);
    loader.want(pages('a', 0, 4));
    expect(calls[1].pages).toEqual([3]);
  });

  it('cancels a request that nobody is looking at any more', () => {
    const loader = new ThumbLoader(200, () => {});
    loader.want(pages('a', 0, 10));
    // Bir kısmı hâlâ görünüyor: sürer.
    loader.want(pages('a', 8, 18));
    expect(mocks.cancel).not.toHaveBeenCalled();
    loader.want(pages('a', 500, 510));
    expect(mocks.cancel).toHaveBeenCalledWith(calls[0].id);
    expect(calls[1].pages[0]).toBe(500);
  });

  it('ignores the end of a cancelled request but keeps what it had drawn', async () => {
    const loader = new ThumbLoader(200, () => {});
    loader.want(pages('a', 0, 10));
    calls[0].send({ page: 0, src: 'x' });
    loader.want(pages('a', 100, 105));
    await calls[0].fail('cancelled');
    expect(calls).toHaveLength(2);
    expect(loader.get({ path: 'a', thumb: 0 })).toBe('x');
    // İptal edilen sayfa çizilememiş sayılmaz; yeniden görününce istenir.
    expect(loader.get({ path: 'a', thumb: 5 })).toBeUndefined();
  });

  it('does not ask forever for pages that make the worker fail', async () => {
    const loader = new ThumbLoader(200, () => {});
    loader.want(pages('a', 0, 3));
    calls[0].send({ page: 0, src: 'x' });
    await calls[0].fail('crashed');
    expect(calls).toHaveLength(1);
    expect([0, 1, 2].map((thumb) => loader.get({ path: 'a', thumb }))).toEqual(['x', null, null]);
  });

  it('keeps a limited number of pictures, but always the visible ones', async () => {
    const loader = new ThumbLoader(200, () => {});
    for (let at = 0; at < 1000; at += 20) {
      loader.want(pages('a', at, at + 20));
      await finish(calls.at(-1)!);
    }
    const kept = pages('a', 0, 1000).filter((w) => loader.get(w) !== undefined);
    expect(kept).toHaveLength(800);
    expect(kept[0].thumb).toBe(200);
  });

  it('does not throw away a picture that has been in view all along', async () => {
    const loader = new ThumbLoader(200, () => {});
    for (let at = 1; at < 1000; at += 20) {
      loader.want([...pages('a', 0, 1), ...pages('a', at, at + 20)]);
      await finish(calls.at(-1)!);
    }
    expect(loader.get({ path: 'a', thumb: 0 })).toBe('data:a0');
    expect(calls.filter((c) => c.pages.includes(0))).toHaveLength(1);
  });

  it('stops for good when the editor closes', async () => {
    const changed = vi.fn();
    const loader = new ThumbLoader(200, changed);
    loader.want(pages('a', 0, 30));
    loader.stop();
    expect(mocks.cancel).toHaveBeenCalledWith(calls[0].id);
    await finish(calls[0]);
    loader.want(pages('a', 40, 50));
    expect(calls).toHaveLength(1);
    expect(changed).not.toHaveBeenCalled();
  });
});
