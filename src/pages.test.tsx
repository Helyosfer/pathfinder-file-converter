// PDF sayfa düzenleyicisi uygulamanın içinde: satırdaki "Sayfalar", bölümdeki "Birleştir", ızgara, kısayollar,
// sürükleme, kaydetme. Gerçek IPC yerine sahte `api` kullanılır.
import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import i18n from './i18n';
import en from './i18n/en.json';
import tr from './i18n/tr.json';
import type { FileInfo, JobResult, PageRef, PagesMode, PdfInfo, PdfThumb, Settings } from './lib/ipc';

const mocks = vi.hoisted(() => ({
  inspect: vi.fn(),
  convert: vi.fn(),
  compress: vi.fn(),
  cancel: vi.fn(),
  pdfInfo: vi.fn(),
  pdfThumbs: vi.fn(),
  pdfSave: vi.fn(),
  pickFiles: vi.fn(),
  pickPdfs: vi.fn(),
  reveal: vi.fn(),
  onDrop: vi.fn(),
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  gpuStatus: vi.fn(),
  appVersion: vi.fn(),
  openh264Status: vi.fn(),
}));
vi.mock('./lib/ipc', () => ({ api: mocks, OPENH264_NOTICE: '' }));

import App from './App';
import { layoutOf, position, ratioOf } from './features/pages/layout';

const pdf = (path: string): FileInfo => ({
  path,
  name: path.split('/').pop()!,
  size: 1_300_000,
  format: 'pdf',
  label: 'PDF',
  kind: 'pdf',
  extMismatch: false,
  targets: [{ format: 'jpeg', label: 'JPG', top: true }],
  error: null,
});
const png = (path: string): FileInfo => ({ ...pdf(path), format: 'png', label: 'PNG', kind: 'image' });

const settings: Settings = {
  version: 1,
  language: 'en',
  outputDir: null,
  perf: { level: 'medium', configured: true, jobs: 2, compressSeconds: 15 },
  advanced: false,
  keepMetadata: false,
  hideCategoryTabs: false,
  look: 'folder',
  thumbnails: false,
  hwVideo: 'auto',
  profiles: [],
  activeProfile: null,
};

const info = (count: number, signed = false, stamp = `${count}`): PdfInfo => ({
  pages: Array.from({ length: count }, (_, thumb) => ({ width: 595, height: 842, thumb })),
  signed,
  stamp,
});
/** Dosya adı → sayfaları ya da hata kodu. */
let docs: Record<string, PdfInfo | string>;

interface Save {
  id: string;
  sources: string[];
  stamps: string[];
  pages: PageRef[];
  mode: PagesMode;
  outDir: string | null;
  progress: (p: number) => Promise<void>;
  done: (r: Partial<JobResult>) => Promise<void>;
  fail: (code: string) => Promise<void>;
}
let saves: Save[];
let dropped: (e: unknown) => void;

beforeEach(() => {
  vi.resetAllMocks();
  docs = { 'a.pdf': info(4), 'التقرير السنوي.pdf': info(4), 'b.pdf': info(2), 'signed.pdf': info(1, true), 'locked.pdf': 'encrypted', 'broken.pdf': 'decode', 'adobe.pdf': 'adobeForm' };
  saves = [];
  mocks.onDrop.mockImplementation(async (h: (e: unknown) => void) => {
    dropped = h;
    return () => {};
  });
  mocks.inspect.mockImplementation(async (paths: string[]) => paths.map((p) => (p.endsWith('.pdf') ? pdf(p) : png(p))));
  mocks.gpuStatus.mockResolvedValue({ available: false });
  mocks.appVersion.mockResolvedValue('0.1.0');
  mocks.getSettings.mockResolvedValue(settings);
  mocks.saveSettings.mockImplementation(async (s: Settings) => s);
  mocks.cancel.mockResolvedValue(undefined);
  mocks.openh264Status.mockResolvedValue({ state: 'notInstalled', enabled: false, version: null, availableVersion: null, lastError: null });
  mocks.pdfInfo.mockImplementation(async (path: string) => {
    const doc = docs[path.split('/').pop()!];
    if (typeof doc === 'string') throw doc;
    return doc;
  });
  mocks.pdfThumbs.mockImplementation(async (_id: string, path: string, pages: number[], _side: number, send: (t: PdfThumb) => void) => {
    for (const page of pages) send({ page, src: `data:image/jpeg;base64,${path.split('/').pop()}-${page}` });
  });
  mocks.pdfSave.mockImplementation(
    (id: string, sources: string[], stamps: string[], pages: PageRef[], mode: PagesMode, outDir: string | null, onProgress: (p: number) => void) =>
      new Promise<JobResult>((resolve, reject) => {
        const settle = (f: () => void) => act(async () => f());
        saves.push({
          id,
          sources,
          stamps,
          pages,
          mode,
          outDir,
          progress: (p) => settle(() => onProgress(p)),
          done: (r) => settle(() => resolve({ files: ['/d/a (1).pdf'], dir: null, ...r })),
          fail: (code) => settle(() => reject(code)),
        });
      }),
  );
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

type User = ReturnType<typeof userEvent.setup>;

/** Uygulamayı verilen dosyalarla açar. */
async function start(...names: string[]): Promise<User> {
  const user = userEvent.setup();
  render(<App />);
  await act(async () => {});
  mocks.pickFiles.mockResolvedValue(names.map((n) => `/d/${n}`));
  await user.click(screen.getByRole('button', { name: 'Choose files' }));
  await act(async () => {});
  return user;
}

const row = (name: string) => screen.getAllByRole('listitem').find((li) => within(li).queryByText(name, { exact: false }))!;

/** Dosyanın satırından düzenleyiciyi açar. */
async function edit(user: User, name: string) {
  await user.click(within(row(name)).getByRole('button', { name: 'Pages' }));
  await act(async () => {});
}
async function merge(user: User) {
  await user.click(screen.getByRole('button', { name: 'Merge' }));
  await act(async () => {});
}

const dialog = () => screen.getByRole('dialog', { name: /PDF pages/ });
const button = (name: string | RegExp) => within(dialog()).getByRole('button', { name });
const cells = () => within(dialog()).getAllByRole('option');
/** Izgaradaki sayfalar: "a.pdf, page 2" → `a2`; dönmüşse `a2>90`. */
const shown = () =>
  cells()
    .map((c) => /: (\w+)\.pdf, page (\d+)(?:, rotated (\d+)°)?/.exec(c.getAttribute('aria-label')!)!)
    .map(([, file, page, deg]) => `${file}${page}${deg ? `>${deg}` : ''}`)
    .join(' ');
const chosen = () => cells().flatMap((c, i) => (c.getAttribute('aria-selected') === 'true' ? [i + 1] : []));

describe('opening the page editor', () => {
  it('is offered on PDF rows only, and merging only for two or more waiting PDFs', async () => {
    const user = await start('a.pdf', 'photo.png');
    expect(screen.getAllByRole('button', { name: 'Pages' })).toHaveLength(1);
    expect(within(row('photo.png')).queryByRole('button', { name: 'Pages' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Merge' })).toBeNull();
    mocks.pickFiles.mockResolvedValue(['/d/b.pdf']);
    await user.click(screen.getByRole('button', { name: 'Choose files' }));
    await act(async () => {});
    expect(screen.getByRole('button', { name: 'Merge' })).toBeInTheDocument();
  });

  it('lists the pages of the file with their pictures and puts the keyboard on them', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await edit(user, 'a.pdf');
    expect(dialog()).toHaveAccessibleName('PDF pages · a.pdf');
    expect(shown()).toBe('a1 a2 a3 a4');
    expect(within(dialog()).getByText('4 pages')).toBeInTheDocument();
    expect(within(dialog()).getByRole('listbox')).toHaveFocus();
    expect(mocks.pdfInfo).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(cells()[2].querySelector('img')).toHaveAttribute('src', 'data:image/jpeg;base64,a.pdf-2'));
  });

  it('merges the waiting PDFs in list order', async () => {
    const user = await start('b.pdf', 'a.pdf');
    await merge(user);
    expect(shown()).toBe('b1 b2 a1 a2 a3 a4');
    expect(within(dialog()).getByRole('list', { name: 'Files' })).toHaveTextContent('b.pdf2a.pdf4');
    await user.click(button('Save as one PDF'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(saves).toHaveLength(1);
    expect(saves[0]).toMatchObject({ sources: ['/d/b.pdf', '/d/a.pdf'], stamps: ['2', '4'], mode: 'single', outDir: null });
    expect(saves[0].pages.map((p) => [p.source, p.page])).toEqual([[0, 0], [0, 1], [1, 0], [1, 1], [1, 2], [1, 3]]);
    // İş, ilk dosyanın satırında; öteki satır beklemede.
    await saves[0].progress(0.4);
    expect(within(row('b.pdf')).getByText('40%')).toBeInTheDocument();
    await saves[0].done({ files: ['/d/b (1).pdf'] });
    expect(within(row('b.pdf')).getByText('2 PDFs merged: b (1).pdf')).toBeInTheDocument();
    expect(within(row('a.pdf')).getByRole('button', { name: 'Pages' })).toBeInTheDocument();
  });

  it('cuts long names at their end, also when they are written from right to left', async () => {
    const user = await start('التقرير السنوي.pdf', 'b.pdf');
    await merge(user);
    const names = within(dialog()).getAllByText('التقرير السنوي.pdf');
    // Dosyanın düğmesi ve dört sayfası.
    expect(names.map((e) => e.dir)).toEqual(Array(5).fill('auto'));
  });

  it('says that a page without a preview is saved all the same', async () => {
    docs['a.pdf'] = { pages: [{ width: 595, height: 842, thumb: null }, { width: 595, height: 842, thumb: 1 }], signed: false, stamp: 'c' };
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    expect(cells()[0]).toHaveAccessibleName('1 of 2: a.pdf, page 1, No preview, the page is saved all the same');
    expect(cells()[1]).toHaveAccessibleName('2 of 2: a.pdf, page 2');
    await user.click(button('Save as one PDF'));
    expect(saves[0].pages.map((p) => p.page)).toEqual([0, 1]);
  });

  it('draws only the pages in view of a very long document', async () => {
    docs['a.pdf'] = info(1000);
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    expect(cells().length).toBeLessThan(60);
    expect(cells()[0]).toHaveAttribute('aria-setsize', '1000');
    await vi.waitFor(() => expect(cells()[0].querySelector('img')).not.toBeNull());
    const asked = mocks.pdfThumbs.mock.calls.flatMap((c) => c[2] as number[]);
    expect(asked.length).toBeLessThanOrEqual(cells().length);
  });
});

describe('editing with the keyboard', () => {
  it('moves, extends, rotates, reorders, deletes and undoes', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}');
    expect(chosen()).toEqual([1]);
    await user.keyboard('{ArrowRight}{Shift>}{ArrowRight}{/Shift}');
    expect(chosen()).toEqual([2, 3]);
    expect(within(dialog()).getByText('2 pages selected')).toBeInTheDocument();
    await user.keyboard('r');
    expect(shown()).toBe('a1 a2>90 a3>90 a4');
    await user.keyboard('{Shift>}R{/Shift}');
    expect(shown()).toBe('a1 a2 a3 a4');
    await user.keyboard('{Shift>}R{/Shift}');
    expect(shown()).toBe('a1 a2>270 a3>270 a4');
    await user.keyboard('{Control>}{ArrowLeft}{/Control}');
    expect(shown()).toBe('a2>270 a3>270 a1 a4');
    expect(within(dialog()).getByRole('status')).toHaveTextContent('Moved to position 1');
    await user.keyboard('{Control>}{End}{/Control}');
    expect(shown()).toBe('a1 a4 a2>270 a3>270');
    await user.keyboard('{Delete}');
    expect(shown()).toBe('a1 a4');
    await user.keyboard('{Control>}z{/Control}');
    expect(shown()).toBe('a1 a4 a2>270 a3>270');
    await user.keyboard('{Control>}y{/Control}');
    expect(shown()).toBe('a1 a4');
    await user.keyboard('{Control>}a{/Control}');
    expect(chosen()).toEqual([1, 2]);
    await user.keyboard(' ');
    expect(chosen()).toHaveLength(1);
  });

  it('can select pages that are not next to each other', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Alt>}{ArrowRight}{ArrowRight}{/Alt} ');
    expect(chosen()).toEqual([1, 3]);
    await user.keyboard('{Alt>}{End}{/Alt} {Alt>}{ArrowLeft}{/Alt} ');
    expect(chosen()).toEqual([1, 4]);
    await user.keyboard('{Delete}');
    expect(shown()).toBe('a2 a3');
  });

  it('works wherever the focus is inside the editor, and never outside it', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}');
    act(() => button('Add PDF').focus());
    await user.keyboard('r');
    expect(shown()).toBe('a1>90 a2 a3 a4');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    await user.keyboard('{Delete}');
    expect(row('a.pdf')).toBeInTheDocument();
  });

  it('leaves the keyboard at the file after saving, although the button that opened the editor is gone', async () => {
    const user = await start('b.pdf', 'a.pdf');
    act(() => within(row('a.pdf')).getByRole('button', { name: 'Pages' }).focus());
    await user.keyboard('{Enter}');
    act(() => button('Save as one PDF').focus());
    await user.keyboard('{Enter}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(row('a.pdf').contains(document.activeElement)).toBe(true);
    // Tuş basılı kalsa da hiçbir düğmeye basmış olmaz; sıradaki durak iptaldir.
    expect(document.activeElement).not.toBeInstanceOf(HTMLButtonElement);
    await user.tab();
    expect(within(row('a.pdf')).getByRole('button', { name: 'Cancel a.pdf' })).toHaveFocus();
  });

  it('keeps the keyboard on the pages when a used button goes dark', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    const grid = within(dialog()).getByRole('listbox');
    await user.click(cells()[1]);
    await user.click(button('Delete'));
    expect(button('Delete')).toBeDisabled();
    expect(grid).toHaveFocus();
    await user.click(button('Undo'));
    expect(button('Undo')).toBeDisabled();
    expect(grid).toHaveFocus();
    await user.click(button('Extract selected (1)'));
    expect(button('Extract selected (1)')).toBeDisabled();
    expect(grid).toHaveFocus();
  });
});

describe('editing with the mouse', () => {
  /** Sınama ortamında ölçü yoktur: ızgara 800×600 varsayılır. */
  const at = (i: number, side: 'left' | 'right') => {
    const l = layoutOf(800, 600, cells().length, ratioOf([[595, 842]]));
    const { x, y } = position(l, i);
    return { clientX: side === 'left' ? x + 6 : x + l.w - 6, clientY: y + 40 };
  };
  const drag = (from: number, to: number, side: 'left' | 'right', drop = true) => {
    const cell = cells()[from];
    fireEvent.pointerDown(cell, { ...at(from, 'left'), button: 0, buttons: 1, pointerId: 1, pointerType: 'mouse' });
    fireEvent.pointerMove(cell, { ...at(to, side), buttons: 1, pointerId: 1 });
    if (!drop) return;
    fireEvent.pointerUp(cell, { ...at(to, side), pointerId: 1 });
    // Tarayıcı bırakmadan sonra bir de tıklama gönderir.
    fireEvent.click(within(dialog()).getByRole('listbox'));
  };

  it('selects with a click, Ctrl and Shift', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.click(cells()[3]);
    expect(chosen()).toEqual([4]);
    await user.keyboard('{Control>}');
    await user.click(cells()[0]);
    await user.keyboard('{/Control}');
    expect(chosen()).toEqual([1, 4]);
    await user.keyboard('{Shift>}');
    await user.click(cells()[2]);
    await user.keyboard('{/Shift}');
    expect(chosen()).toEqual([1, 2, 3]);
    await user.click(button('Clear selection'));
    expect(chosen()).toEqual([]);
    await user.click(button('Select all'));
    expect(chosen()).toEqual([1, 2, 3, 4]);
    await user.click(within(dialog()).getByRole('listbox'));
    expect(chosen()).toEqual([]);
  });

  it('drags one page, or all selected pages when one of them is dragged', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    drag(0, 2, 'right');
    expect(shown()).toBe('a2 a3 a1 a4');
    expect(chosen()).toEqual([3]);
    await user.click(cells()[0]);
    await user.keyboard('{Control>}');
    await user.click(cells()[3]);
    await user.keyboard('{/Control}');
    drag(3, 1, 'right');
    expect(shown()).toBe('a3 a2 a4 a1');
    await user.click(button('Undo'));
    await user.click(button('Undo'));
    expect(shown()).toBe('a1 a2 a3 a4');
  });

  it('gives up a drag on Escape without closing the editor', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    drag(0, 3, 'right', false);
    expect(within(dialog()).getByText('1 page')).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(within(dialog()).queryByText('1 page')).toBeNull();
    fireEvent.pointerUp(cells()[0], { pointerId: 1 });
    expect(shown()).toBe('a1 a2 a3 a4');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('drops the page under the pointer after scrolling with the wheel', async () => {
    docs['a.pdf'] = info(200);
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    const grid = within(dialog()).getByRole('listbox');
    const l = layoutOf(800, 600, 200, ratioOf([[595, 842]]));
    drag(1, 1, 'right', false);
    grid.scrollTop = 10 * (position(l, l.cols).y - position(l, 0).y);
    fireEvent.scroll(grid);
    fireEvent.pointerUp(grid, { pointerId: 1 });
    // On satır aşağıda, aynı sütunun sağı.
    expect(within(dialog()).getByRole('status')).toHaveTextContent(`Moved to position ${10 * l.cols + 2}`);
  });

  it('shows no tooltip over the target while dragging', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    const tips = () => cells().map((c) => c.title);
    expect(tips()[1]).toBe('2 of 4: a.pdf, page 2');
    drag(0, 2, 'right', false);
    expect(tips()).toEqual(['', '', '', '']);
    await user.keyboard('{Escape}');
    expect(tips()[1]).toBe('2 of 4: a.pdf, page 2');
  });

  it('leaves no trace of a dragged page that is deleted meanwhile', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    drag(0, 2, 'right', false);
    expect(within(dialog()).getByText('1 page')).toBeInTheDocument();
    await user.keyboard('{Delete}');
    expect(within(dialog()).queryByText('0 pages')).toBeNull();
    fireEvent.pointerUp(cells()[0], { pointerId: 1 });
    expect(shown()).toBe('a2 a3 a4');
  });

  it('does not take a shaky click or a finger swipe for a drag', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    const cell = cells()[0];
    await user.click(button('Select all'));
    fireEvent.pointerDown(cell, { clientX: 50, clientY: 50, button: 0, buttons: 1, pointerId: 1, pointerType: 'mouse' });
    fireEvent.pointerMove(cell, { clientX: 53, clientY: 52, buttons: 1, pointerId: 1 });
    fireEvent.pointerUp(cell, { clientX: 53, clientY: 52, pointerId: 1 });
    fireEvent.click(cell);
    expect(chosen()).toEqual([1]);
    fireEvent.pointerDown(cell, { clientX: 50, clientY: 50, button: 0, buttons: 1, pointerId: 2, pointerType: 'touch' });
    fireEvent.pointerMove(cell, { clientX: 600, clientY: 50, buttons: 1, pointerId: 2 });
    fireEvent.pointerUp(cell, { pointerId: 2 });
    expect(shown()).toBe('a1 a2 a3 a4');
  });
});

describe('saving', () => {
  it('writes the pages of one file to a new PDF', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.click(button('Save as one PDF'));
    expect(saves[0]).toMatchObject({ sources: ['/d/a.pdf'], mode: 'single' });
    await saves[0].done({});
    expect(within(row('a.pdf')).getByText('Saved as a (1).pdf')).toBeInTheDocument();
  });

  it('writes every page to its own file', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}');
    await user.click(button('One PDF per page'));
    expect(saves[0]).toMatchObject({ sources: ['/d/a.pdf'], mode: 'each' });
    expect(saves[0].pages.map((p) => p.page)).toEqual([1, 2, 3]);
    await saves[0].done({ files: ['/d/a/a-01.pdf', '/d/a/a-02.pdf', '/d/a/a-03.pdf'], dir: '/d/a' });
    expect(within(row('a.pdf')).getByText('3 pages saved in the “a” folder')).toBeInTheDocument();
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Show in folder' }));
    expect(mocks.reveal).toHaveBeenCalledWith('/d/a');
  });

  it('extracts the selected pages and stays open to show the result', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}r{Shift>}{ArrowRight}{/Shift}');
    await user.click(button('Extract selected (2)'));
    expect(saves[0]).toMatchObject({ mode: 'single', pages: [{ source: 0, page: 0, rotate: 90 }, { source: 0, page: 1, rotate: 0 }] });
    await saves[0].progress(0.3);
    expect(within(dialog()).getByRole('progressbar', { name: 'Saving' })).toHaveAttribute('aria-valuenow', '30');
    expect(button('Save as one PDF')).toBeDisabled();
    await saves[0].done({ files: ['/d/a (1).pdf'], notes: ['attachments', 'tags'] });
    expect(within(dialog()).getByText('Saved as a (1).pdf')).toBeInTheDocument();
    expect(within(dialog()).getByText('Different or missing: attached files, accessibility tags')).toBeInTheDocument();
    await user.click(button('Show in folder'));
    expect(mocks.reveal).toHaveBeenCalledWith('/d/a (1).pdf');
    expect(shown()).toBe('a1>90 a2 a3 a4');
    expect(button('Save as one PDF')).toBeEnabled();
  });

  it('can cancel an extraction from the editor', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}');
    await user.click(button('Extract selected (1)'));
    await saves[0].progress(0.3);
    await user.click(button('Cancel'));
    expect(mocks.cancel).toHaveBeenCalledWith(saves[0].id);
    expect(button('Extract selected (1)')).toBeEnabled();
  });

  it('warns that a digital signature will not be valid before anything is saved', async () => {
    const user = await start('a.pdf', 'signed.pdf');
    await merge(user);
    expect(within(dialog()).getByText(/digital signature won't be valid.*signed\.pdf/)).toBeInTheDocument();
    await user.click(within(dialog()).getByRole('button', { name: /signed\.pdf/ }));
    await user.keyboard('{Delete}');
    expect(within(dialog()).queryByText(/digital signature/)).toBeNull();
    await user.keyboard('{Control>}z{/Control}');
    await user.click(button('Save as one PDF'));
    await saves[0].done({ notes: ['signature'] });
    // Satırda kesilen liste düğmenin açtığı pencerede bütündür; klavyeyle de açılır.
    const lost = within(row('a.pdf')).getByRole('button', { name: 'Different or missing: digital signature' });
    expect(lost.title).toBe(`Different or missing: digital signature\n${en.pages.notesHint}`);
    lost.focus();
    await user.keyboard('{Enter}');
    const list = screen.getByRole('dialog', { name: 'Different or missing' });
    expect(within(list).getAllByRole('listitem').map((li) => li.textContent)).toEqual(['digital signature']);
    expect(list).toHaveTextContent(en.pages.notesHint);
    expect(list).toContainElement(document.activeElement as HTMLElement);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(lost).toHaveFocus();
  });

  it('does not blame the first file when another one of a merge has vanished', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await merge(user);
    await user.keyboard('{Control>}a{/Control}');
    await user.click(button('Extract selected (6)'));
    await saves[0].fail('notFound');
    const text = 'One of the merged PDFs could not be read. The file no longer exists.';
    expect(within(dialog()).getByText(text)).toBeInTheDocument();
    await user.click(button('Save as one PDF'));
    await saves[1].fail('notFound');
    expect(within(row('a.pdf')).getByText(text)).toBeInTheDocument();
    // Satırdaki dosya hiç açılamamışsa sayfalar yalnızca ötekindendir.
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Remove' }));
    mocks.pickFiles.mockResolvedValue(['/d/locked.pdf', '/d/b.pdf']);
    await user.click(screen.getByRole('button', { name: 'Choose files' }));
    await act(async () => {});
    await user.click(within(row('b.pdf')).getByRole('button', { name: 'Remove' }));
    await user.click(screen.getByRole('button', { name: 'Choose files' }));
    await act(async () => {});
    await merge(user);
    await user.click(button('Save as one PDF'));
    await saves[2].fail('notFound');
    expect(within(row('locked.pdf')).getByText(text)).toBeInTheDocument();
    // Diskle ilgili hata dosyalardan birinin değildir; tek dosyada neden açıktır.
    await user.click(within(row('locked.pdf')).getByRole('button', { name: 'Try again' }));
    await saves[3].fail('noSpace');
    expect(within(row('locked.pdf')).getByText('The disk is full.')).toBeInTheDocument();
    await edit(user, 'b.pdf');
    await user.click(button('Save as one PDF'));
    await saves[4].fail('notFound');
    expect(within(row('b.pdf')).getByText('The file no longer exists.')).toBeInTheDocument();
  });

  it('has nothing to save when no page is left', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{Control>}a{/Control}{Delete}');
    expect(within(dialog()).getByText(/No pages left/)).toBeInTheDocument();
    expect(button('Save as one PDF')).toBeDisabled();
    expect(button('One PDF per page')).toBeDisabled();
  });

  it('waits until every file is read', async () => {
    let read!: (i: PdfInfo) => void;
    mocks.pdfInfo.mockImplementation((path: string) =>
      path.endsWith('b.pdf') ? new Promise<PdfInfo>((r) => (read = r)) : Promise.resolve(info(1)),
    );
    const user = await start('a.pdf', 'b.pdf');
    await merge(user);
    expect(shown()).toBe('a1');
    expect(button('Save as one PDF')).toBeDisabled();
    await act(async () => read(info(2)));
    expect(shown()).toBe('a1 b1 b2');
    expect(button('Save as one PDF')).toBeEnabled();
  });
});

describe('files that cannot be opened', () => {
  it('says which one and why, and works with the others', async () => {
    const user = await start('locked.pdf', 'b.pdf', 'broken.pdf');
    await merge(user);
    expect(shown()).toBe('b1 b2');
    expect(within(dialog()).getByText('locked.pdf could not be opened. The file has a password or usage restrictions.')).toBeInTheDocument();
    expect(within(dialog()).getByText(/^broken\.pdf could not be opened\. /)).toBeInTheDocument();
    await user.click(button('Save as one PDF'));
    // Çıktının adı yine ilk dosyadan gelir; açılamayan dosyalardan sayfa istenmez.
    expect(saves[0].sources).toEqual(['/d/locked.pdf', '/d/b.pdf']);
    expect(saves[0].pages.map((p) => p.source)).toEqual([1, 1]);
  });

  it('explains that a form made for Adobe Reader has no pages', async () => {
    const user = await start('adobe.pdf');
    await edit(user, 'adobe.pdf');
    expect(within(dialog()).getByText(`adobe.pdf could not be opened. ${en.errors.adobeForm}`)).toBeInTheDocument();
    expect(tr.errors).toHaveProperty('adobeForm');
  });

  it('offers nothing to save when the only file is locked', async () => {
    const user = await start('locked.pdf');
    await edit(user, 'locked.pdf');
    expect(within(dialog()).getByText(/password or usage restrictions/)).toBeInTheDocument();
    expect(within(dialog()).queryAllByRole('option')).toEqual([]);
    expect(within(dialog()).queryByText(/No pages left/)).toBeNull();
    expect(button('Save as one PDF')).toBeDisabled();
  });
});

describe('adding more PDFs', () => {
  it('adds the chosen file at the end, selected', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    mocks.pickPdfs.mockResolvedValue(['/x/b.pdf']);
    await user.click(button('Add PDF'));
    await act(async () => {});
    expect(shown()).toBe('a1 a2 a3 a4 b1 b2');
    expect(chosen()).toEqual([5, 6]);
    expect(within(dialog()).getByRole('listbox')).toHaveFocus();
    await user.keyboard('{Control>}{Home}{/Control}');
    await user.click(button('Save as one PDF'));
    expect(saves[0].sources).toEqual(['/d/a.pdf', '/x/b.pdf']);
    expect(saves[0].pages.map((p) => p.source)).toEqual([1, 1, 0, 0, 0, 0]);
  });

  it('takes files dropped on the window, but only PDFs', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await act(async () => dropped({ type: 'over' }));
    expect(within(dialog()).getByText('Drop a PDF to add it')).toBeInTheDocument();
    expect(screen.queryByText('Drop to add')).toBeNull();
    await act(async () => dropped({ type: 'drop', paths: ['/x/b.pdf', '/x/photo.png'] }));
    expect(shown()).toBe('a1 a2 a3 a4 b1 b2');
    expect(within(dialog()).getByText(/Only PDFs can be added here/)).toBeInTheDocument();
    await user.keyboard('{Escape}');
    // Listeye karışmadılar.
    expect(screen.queryByText('photo.png')).toBeNull();
    expect(screen.queryByText('b.pdf')).toBeNull();
    await act(async () => dropped({ type: 'drop', paths: ['/x/photo.png'] }));
    expect(screen.getByText('photo.png')).toBeInTheDocument();
  });
});

describe('closing without saving', () => {
  it('goes on where it was left', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}{Escape}');
    await edit(user, 'b.pdf');
    expect(shown()).toBe('b1 b2');
    await user.click(button('Close'));
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a2 a3 a4');
    await user.keyboard('{Control>}z{/Control}');
    expect(shown()).toBe('a1 a2 a3 a4');
  });

  it('is not forgotten because some pages were extracted before', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}{ArrowRight}');
    await user.click(button('Extract selected (1)'));
    await saves[0].done({});
    await user.keyboard('{Escape}');
    await user.click(within(row('b.pdf')).getByRole('button', { name: 'Remove' }));
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Start over' }));
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a2 a3 a4');
  });

  it('starts afresh after a successful save, but not after a failed one', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}');
    await user.click(button('Save as one PDF'));
    await saves[0].fail('noSpace');
    expect(within(row('a.pdf')).getByText('The disk is full.')).toBeInTheDocument();
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Start over' }));
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a2 a3 a4');
    await user.click(button('Save as one PDF'));
    await saves[1].done({});
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Start over' }));
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a1 a2 a3 a4');
  });

  it('says that a file has changed and shows its new pages instead of the old arrangement', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}');
    await user.click(button('Save as one PDF'));
    await saves[0].fail('changed');
    // Yeniden denemek aynı sonucu verirdi.
    expect(within(row('a.pdf')).getByText(en.errors.changed)).toBeInTheDocument();
    expect(within(row('a.pdf')).queryByRole('button', { name: 'Try again' })).toBeNull();
    docs['a.pdf'] = info(5);
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Start over' }));
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a1 a2 a3 a4 a5');
    expect(within(dialog()).getByRole('alert')).toHaveTextContent('Changed in the meantime: a.pdf.');
    expect(button('Undo')).toBeDisabled();
    await user.keyboard('{ArrowRight}{Delete}');
    await user.click(button('Save as one PDF'));
    expect(saves[1]).toMatchObject({ stamps: ['5'] });
  });

  it('forgets the arrangement of a file that was removed and added again', async () => {
    const user = await start('a.pdf');
    await edit(user, 'a.pdf');
    await user.keyboard('{ArrowRight}{Delete}{Escape}');
    await user.click(within(row('a.pdf')).getByRole('button', { name: 'Remove' }));
    docs['a.pdf'] = info(2);
    await user.click(screen.getByRole('button', { name: 'Choose files' }));
    await act(async () => {});
    await edit(user, 'a.pdf');
    expect(shown()).toBe('a1 a2');
  });

  it('forgets a merge when one of its files was dropped again, as it may have changed', async () => {
    const user = await start('a.pdf', 'b.pdf');
    await merge(user);
    await user.keyboard('{ArrowRight}{Delete}{Escape}');
    await merge(user);
    expect(shown()).toBe('a2 a3 a4 b1 b2');
    await user.keyboard('{Escape}');
    docs['b.pdf'] = info(1);
    await act(async () => dropped({ type: 'drop', paths: ['/d/b.pdf'] }));
    await merge(user);
    expect(shown()).toBe('a1 a2 a3 a4 b1');
  });
});

it('every note of the page tool has a text', () => {
  for (const code of ['signature', 'attachments', 'formScripts', 'conformance', 'tags', 'damaged']) {
    expect(en.row.note, code).toHaveProperty(code);
    expect(tr.row.note, code).toHaveProperty(code);
  }
});
