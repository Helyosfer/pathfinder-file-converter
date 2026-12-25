// E-kitap ayarları penceresi: EPUB'un yanındaki düğmeden kitabın istenmesine kadar. Gerçek IPC yerine
// sahte `api` kullanılır.
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import i18n from './i18n';
import en from './i18n/en.json';
import type { DropEvent, EbookCover, EbookPreview, FileInfo, JobResult, Settings } from './lib/ipc';

const mocks = vi.hoisted(() => ({
  inspect: vi.fn(),
  convert: vi.fn(),
  createEbook: vi.fn(),
  ebookPreview: vi.fn(),
  ebookCover: vi.fn(),
  pickPicture: vi.fn(),
  pickFiles: vi.fn(),
  cancel: vi.fn(),
  reveal: vi.fn(),
  onDrop: vi.fn(),
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
}));

vi.mock('./lib/ipc', () => ({ api: mocks, OPENH264_NOTICE: '' }));

import App from './App';

const docx = (path: string): FileInfo => ({
  path,
  name: path.split('/').pop()!,
  size: 54_000,
  format: 'docx',
  label: 'DOCX',
  kind: 'document',
  extMismatch: false,
  targets: [
    { format: 'pdf', label: 'PDF', top: true },
    { format: 'epub', label: 'EPUB', top: true },
  ],
  error: null,
});

const settings = (over: Partial<Settings> = {}): Settings => ({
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
  ...over,
});

const list = (titles: string[], levels: number[] = []) => ({
  count: titles.length,
  items: titles.map((title, i) => ({ title, level: levels[i] ?? 0 })),
});

const preview = (over: Partial<EbookPreview> = {}): EbookPreview => ({
  title: 'Kayıp Şehir',
  author: 'Ayşe Öz',
  language: 'tr-TR',
  ownCover: false,
  cover: null,
  file: 'hikaye.epub',
  chapters: {
    auto: list(['Bölüm 1', 'Bölüm 2']),
    topHeading: list(['Bölüm 1', 'Bölüm 2']),
    everyHeading: list(['Bölüm 1', 'Sahne', 'Bölüm 2'], [0, 1, 0]),
    pageBreaks: list([]),
    single: list([]),
  },
  ...over,
});

let drop!: (e: DropEvent) => void;

beforeEach(() => {
  vi.resetAllMocks();
  mocks.onDrop.mockImplementation(async (h: (e: DropEvent) => void) => {
    drop = h;
    return () => {};
  });
  mocks.inspect.mockImplementation(async (paths: string[]) => paths.map(docx));
  mocks.getSettings.mockResolvedValue(settings());
  mocks.saveSettings.mockImplementation(async (s: Settings) => s);
  mocks.cancel.mockResolvedValue(undefined);
  mocks.ebookPreview.mockResolvedValue(preview());
  mocks.ebookCover.mockResolvedValue({ width: 1600, height: 2560, image: [255, 216, 255] });
  mocks.createEbook.mockReturnValue(new Promise(() => {}));
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

const PATH = '/b/hikaye.docx';

async function start(s: Settings = settings(), paths = [PATH]) {
  mocks.getSettings.mockResolvedValue(s);
  const user = userEvent.setup();
  render(<App />);
  await act(async () => {});
  await act(async () => drop({ type: 'drop', paths }));
  return user;
}

const gear = () => screen.getAllByRole('button', { name: 'E-book settings' })[0];

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(gear());
  await act(async () => {});
  const dialog = screen.getByRole('dialog', { name: 'E-book settings' });
  return {
    dialog,
    title: () => within(dialog).getByRole<HTMLInputElement>('textbox', { name: 'Book title' }),
    author: () => within(dialog).getByRole<HTMLInputElement>('textbox', { name: 'Author' }),
    language: () => within(dialog).getByRole<HTMLSelectElement>('combobox', { name: 'Book language' }),
    layout: (name: string) => within(dialog).getByRole('radio', { name }),
    button: (name: string) => within(dialog).getByRole('button', { name }),
  };
}

describe('E-book settings', () => {
  it('leaves the one-click EPUB as it was', async () => {
    mocks.convert.mockReturnValue(new Promise(() => {}));
    const user = await start(settings(), [PATH, '/b/ikinci.docx']);
    // Toplu düğmenin ve tek tıkın ayarı yoktur.
    const bulk = screen.getByRole('group', { name: 'Documents: convert all to' });
    expect(within(bulk).queryByRole('button', { name: 'E-book settings' })).toBeNull();
    await user.click(within(bulk).getByRole('button', { name: 'EPUB' }));
    expect(mocks.convert).toHaveBeenCalledTimes(2);
    expect(mocks.convert).toHaveBeenCalledWith(expect.any(String), PATH, 'epub', null, expect.any(Function));
    expect(mocks.createEbook).not.toHaveBeenCalled();
    expect(mocks.ebookPreview).not.toHaveBeenCalled();
  });

  it('opens filled from the document and creates the book as asked', async () => {
    const user = await start(settings({ outputDir: '/out' }));
    let finish!: (r: JobResult) => void;
    mocks.createEbook.mockReturnValue(new Promise<JobResult>((r) => (finish = r)));
    const d = await openDialog(user);
    expect(mocks.ebookPreview).toHaveBeenCalledWith(PATH, '/out');
    expect(d.title()).toHaveValue('Kayıp Şehir');
    expect(d.title()).toHaveFocus();
    expect(d.author()).toHaveValue('Ayşe Öz');
    expect(d.language()).toHaveValue('tr-TR');
    expect(d.layout('Automatic')).toBeChecked();
    expect(within(d.dialog).getByText('2 chapters')).toBeInTheDocument();

    await user.clear(d.title());
    await user.type(d.title(), 'Gece Treni');
    await user.selectOptions(d.language(), 'English');
    await user.click(d.layout('All headings'));
    await user.click(d.button('Create e-book'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(mocks.createEbook).toHaveBeenCalledWith(
      expect.any(String),
      PATH,
      { title: 'Gece Treni', author: 'Ayşe Öz', language: 'en', cover: null, chapters: 'everyHeading' },
      '/out',
      expect.any(Function),
    );
    expect(mocks.convert).not.toHaveBeenCalled();
    await act(async () => finish({ files: ['/out/hikaye.epub'], dir: null }));
    expect(screen.getByText('Saved as hikaye.epub')).toBeInTheDocument();
  });

  it('shows the chapters of the chosen layout', async () => {
    const user = await start();
    const d = await openDialog(user);
    const chapters = () => within(within(d.dialog).getByRole('list', { name: 'Chapters' })).getAllByRole('listitem');
    expect(chapters().map((l) => l.textContent)).toEqual(['Bölüm 1', 'Bölüm 2']);
    // Seçeneklerin yanında kaç bölüm verdikleri yazar.
    expect(d.layout('All headings').closest('label')).toHaveTextContent('3');
    expect(d.layout('Page breaks').closest('label')).toHaveTextContent('none');

    await user.click(d.layout('All headings'));
    expect(within(d.dialog).getByText('3 chapters')).toBeInTheDocument();
    expect(chapters().map((l) => l.textContent)).toEqual(['Bölüm 1', 'Sahne', 'Bölüm 2']);
    expect(chapters()[1]).toHaveStyle({ paddingLeft: '12px' });

    await user.keyboard('{ArrowDown}');
    expect(d.layout('Page breaks')).toBeChecked();
    expect(within(d.dialog).queryByRole('list')).toBeNull();
    expect(within(d.dialog).getByText(/no page breaks added by hand/)).toBeInTheDocument();
    await user.click(d.layout('One piece'));
    expect(within(d.dialog).getByText(/runs as one piece/)).toBeInTheDocument();
  });

  it('starts like a one-click book and says which layout finds more chapters', async () => {
    const ordinals = ['Birinci Bölüm', 'İkinci Bölüm', 'Altıncı Bölüm'];
    const only = list(['Kayıp Şehir']);
    mocks.ebookPreview.mockResolvedValueOnce(
      preview({ chapters: { ...preview().chapters, auto: only, topHeading: only, everyHeading: list(['Kayıp Şehir', ...ordinals]) } }),
    );
    const user = await start();
    const d = await openDialog(user);
    expect(d.layout('Automatic')).toBeChecked();
    const tip = '“All headings” finds 4 chapters.';
    expect(within(d.dialog).getByText(tip)).toBeInTheDocument();
    await user.click(d.layout('All headings'));
    expect(within(d.dialog).queryByText(tip)).toBeNull();
  });

  it('says how many chapters are left out of a very long list', async () => {
    const many = { count: 620, items: list(Array.from({ length: 500 }, (_, i) => `${i + 1}. gün`)).items };
    mocks.ebookPreview.mockResolvedValue(preview({ chapters: { ...preview().chapters, auto: many } }));
    const d = await openDialog(await start());
    expect(within(d.dialog).getByText('620 chapters')).toBeInTheDocument();
    expect(within(d.dialog).getByText('and 120 more')).toBeInTheDocument();
  });

  it('picks, replaces and removes a cover', async () => {
    const user = await start();
    const d = await openDialog(user);
    expect(within(d.dialog).getByText('Without one, your phone shows a plain cover.')).toBeInTheDocument();
    mocks.pickPicture.mockResolvedValue('/r/kapak.heic');
    await user.click(d.button('Choose a cover'));
    expect(mocks.ebookCover).toHaveBeenCalledWith('/r/kapak.heic');
    expect(d.dialog.querySelector('img')).toHaveAttribute('src', 'data:image/jpeg;base64,/9j/');

    // Açılamayan resim önceki kapağı bozmaz.
    mocks.pickPicture.mockResolvedValue('/r/bozuk.png');
    mocks.ebookCover.mockRejectedValueOnce('cover');
    await user.click(d.button('Change'));
    expect(within(d.dialog).getByRole('alert')).toHaveTextContent("This picture couldn't be opened.");
    expect(d.dialog.querySelector('img')).not.toBeNull();

    // Vazgeçilen seçim hiçbir şeyi değiştirmez.
    mocks.pickPicture.mockResolvedValue(null);
    await user.click(d.button('Change'));
    expect(mocks.ebookCover).toHaveBeenCalledTimes(2);

    await user.click(d.button('Remove'));
    expect(d.dialog.querySelector('img')).toBeNull();
    mocks.pickPicture.mockResolvedValue('/r/kapak.heic');
    await user.click(d.button('Choose a cover'));
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2].cover).toBe('/r/kapak.heic');
  });

  it('puts no removed cover into the book', async () => {
    const user = await start();
    const d = await openDialog(user);
    await act(async () => drop({ type: 'drop', paths: ['/r/kapak.jpg'] }));
    await user.click(d.button('Remove'));
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2].cover).toBeNull();
  });

  it('uses the picture chosen last, however late the earlier one opens', async () => {
    const opening: Record<string, { ok: (c: EbookCover) => void; fail: (e: string) => void }> = {};
    mocks.ebookCover.mockImplementation((path: string) => new Promise<EbookCover>((ok, fail) => (opening[path] = { ok, fail })));
    const user = await start();
    const d = await openDialog(user);
    const put = (path: string) => act(async () => drop({ type: 'drop', paths: [path] }));
    await put('/r/yavas.jpg');
    // Resim açılırken kitap oluşturulamaz: seçilen kapak kitaba girmemiş olurdu.
    expect(d.button('Create e-book')).toBeDisabled();
    await put('/r/bozuk.jpg');
    await put('/r/hizli.jpg');
    await act(async () => opening['/r/hizli.jpg'].ok({ width: 1600, height: 2560, image: [255, 216, 255] }));
    await act(async () => opening['/r/yavas.jpg'].ok({ width: 300, height: 450, image: [1] }));
    await act(async () => opening['/r/bozuk.jpg'].fail('cover'));
    expect(d.dialog.querySelector('img')).toHaveAttribute('src', 'data:image/jpeg;base64,/9j/');
    expect(within(d.dialog).queryByRole('alert')).toBeNull();
    expect(within(d.dialog).queryByText(/^This picture is small/)).toBeNull();
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2].cover).toBe('/r/hizli.jpg');
  });

  it('says where a dragged picture will go', async () => {
    const user = await start();
    const over = 'Drop to add';
    await act(async () => drop({ type: 'over' }));
    expect(screen.getByText(over)).toBeInTheDocument();
    await act(async () => drop({ type: 'leave' }));
    const d = await openDialog(user);
    await act(async () => drop({ type: 'over' }));
    // Pencere açıkken bırakılan resim listeye değil kitaba gider.
    expect(screen.queryByText(over)).toBeNull();
    expect(within(d.dialog).getByText('Drop to use it as the cover.')).toBeInTheDocument();
  });

  it("uses the document's first picture unless another cover is chosen, and warns about poor ones", async () => {
    mocks.ebookPreview.mockResolvedValue(preview({ ownCover: true, cover: [255, 216] }));
    const user = await start();
    const d = await openDialog(user);
    expect(within(d.dialog).getByText('The first picture in the document becomes the cover.')).toBeInTheDocument();
    expect(d.dialog.querySelector('img')).not.toBeNull();
    // Pencere açıkken bırakılan resim kapaktır; listeye eklenmez.
    await act(async () => drop({ type: 'drop', paths: ['/r/dik.jpg'] }));
    expect(mocks.inspect).toHaveBeenCalledTimes(1);
    expect(within(d.dialog).getByText('The first picture in the document stays in the book too.')).toBeInTheDocument();
    mocks.ebookCover.mockResolvedValue({ width: 300, height: 450, image: [255] });
    await act(async () => drop({ type: 'drop', paths: ['/r/kucuk.jpg'] }));
    expect(within(d.dialog).getByText(/^This picture is small \(300\s×\s450\)/)).toBeInTheDocument();
    mocks.ebookCover.mockResolvedValue({ width: 2400, height: 1350, image: [255] });
    await act(async () => drop({ type: 'drop', paths: ['/r/yatay.jpg'] }));
    expect(within(d.dialog).getByText(/^This picture is wide/)).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    // Pencere kapanınca bırakılan dosya yine listeye girer.
    await act(async () => drop({ type: 'drop', paths: ['/b/yeni.docx'] }));
    expect(screen.getByText('yeni.docx')).toBeInTheDocument();
  });

  it('remembers the author for the next book, and that a suggestion was removed', async () => {
    const user = await start(settings(), [PATH, '/b/ikinci.docx']);
    let d = await openDialog(user);
    await user.clear(d.author());
    await user.type(d.author(), ' Gece Kalemi ');
    await user.click(d.button('Create e-book'));
    await waitFor(() => expect(mocks.saveSettings.mock.lastCall![0].ebookAuthor).toBe('Gece Kalemi'));
    // İkinci belgede belgenin yazarı değil, son yazılan ad gelir.
    d = await openDialog(user);
    expect(d.author()).toHaveValue('Gece Kalemi');
    await user.clear(d.author());
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2].author).toBeNull();
    await waitFor(() => expect(mocks.saveSettings.mock.lastCall![0].ebookAuthor).toBe(''));
  });

  it("takes each document's own author, not the last book's, until a name is typed", async () => {
    const user = await start(settings(), [PATH, '/b/ikinci.docx', '/b/ucuncu.docx']);
    let d = await openDialog(user);
    expect(d.author()).toHaveValue('Ayşe Öz');
    await user.click(d.button('Create e-book'));
    // Dokunulmayan öneri hatırlanmaz: ikinci belge başkasınındır.
    expect(mocks.saveSettings).not.toHaveBeenCalled();
    mocks.ebookPreview.mockResolvedValue(preview({ author: 'Can Kaya' }));
    d = await openDialog(user);
    expect(d.author()).toHaveValue('Can Kaya');
    expect(d.author()).toHaveAccessibleDescription('taken from the document');
    await user.click(d.button('Create e-book'));
    // Yazarı yazmayan belgeye son kitabınki önerilir; belgeden alındığı söylenmez.
    mocks.ebookPreview.mockResolvedValue(preview({ author: null }));
    d = await openDialog(user);
    expect(d.author()).toHaveValue('Can Kaya');
    expect(d.author()).not.toHaveAccessibleDescription();
  });

  it('promises the file name the book will really get', async () => {
    let ready!: (p: EbookPreview) => void;
    mocks.ebookPreview.mockReturnValue(new Promise<EbookPreview>((r) => (ready = r)));
    const d = await openDialog(await start());
    // Belge okunmadan ad bilinmez, söz verilmez.
    expect(within(d.dialog).queryByText(/^Will be saved as/)).toBeNull();
    await act(async () => ready(preview({ file: 'hikaye (1).epub' })));
    expect(within(d.dialog).getByText('Will be saved as hikaye (1).epub')).toBeInTheDocument();
  });

  it('lets names written right to left run their own way', async () => {
    mocks.ebookPreview.mockResolvedValue(preview({ title: 'ليلة في المدينة', chapters: { ...preview().chapters, auto: list(['الفصل 1', 'الفصل 2']) } }));
    const d = await openDialog(await start());
    for (const e of [d.title(), d.author(), within(d.dialog).getByText('الفصل 1'), ...within(d.dialog).getAllByText('ليلة في المدينة')])
      expect(e).toHaveAttribute('dir', 'auto');
    // Tarayıcı `li`yi listenin yönüne yaslar; ad kendi yönünden başlamalı, alt başlığın girintisi de orada.
    expect(within(d.dialog).getByText('الفصل 1')).toHaveClass('text-start');
  });

  it('says when the author comes from the document', async () => {
    const user = await start();
    const d = await openDialog(user);
    expect(d.author()).toHaveAccessibleDescription('taken from the document');
    await user.type(d.author(), 'z');
    expect(d.author()).not.toHaveAccessibleDescription();
    expect(within(d.dialog).queryByText('taken from the document')).toBeNull();
  });

  it('does not suggest a name that was removed before', async () => {
    const d = await openDialog(await start(settings({ ebookAuthor: '' })));
    expect(d.author()).toHaveValue('');
  });

  it('comes back with the earlier choices after "Start over"', async () => {
    mocks.createEbook.mockResolvedValue({ files: ['/b/hikaye.epub'], dir: null });
    const user = await start();
    let d = await openDialog(user);
    await user.clear(d.title());
    await user.type(d.title(), 'Başka Ad');
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2].title).toBe('Başka Ad');
    await user.click(await screen.findByRole('button', { name: 'Start over' }));
    d = await openDialog(user);
    expect(d.title()).toHaveValue('Başka Ad');
    expect(d.language()).toHaveValue('tr-TR');
  });

  it('follows a document that was corrected and added again, except where something was typed', async () => {
    mocks.createEbook.mockResolvedValue({ files: ['/b/hikaye.epub'], dir: null });
    const user = await start();
    let d = await openDialog(user);
    await user.selectOptions(d.language(), 'English');
    await user.click(d.button('Create e-book'));
    mocks.ebookPreview.mockResolvedValue(preview({ title: 'Yeni Ad', author: 'A. Öz' }));
    await act(async () => drop({ type: 'drop', paths: [PATH] }));
    d = await openDialog(user);
    expect(d.title()).toHaveValue('Yeni Ad');
    expect(d.author()).toHaveValue('A. Öz');
    expect(d.author()).toHaveAccessibleDescription('taken from the document');
    expect(d.language()).toHaveValue('en');
  });

  it('uses the choices for the EPUB button too, without opening the settings again', async () => {
    const epub = () => within(screen.getByRole('group', { name: 'Convert hikaye.docx to' })).getByRole('button', { name: 'EPUB' });
    const chosen = () => mocks.createEbook.mock.lastCall![2];
    mocks.createEbook.mockResolvedValue({ files: ['/b/hikaye.epub'], dir: null });
    const user = await start();
    expect(gear()).toHaveAttribute('title', 'E-book settings: title, author, cover, chapters');
    const d = await openDialog(user);
    await user.clear(d.title());
    await user.type(d.title(), 'Benim Kitabım');
    await act(async () => drop({ type: 'drop', paths: ['/r/kapak.jpg'] }));
    await user.keyboard('{Escape}');
    expect(gear()).toHaveAttribute('title', 'E-book settings chosen. The EPUB button uses them too.');
    await user.click(epub());
    // Dokunulmayan dili belge belirler; pencerede görülen yazar da kitaba girer.
    const first = { title: 'Benim Kitabım', author: 'Ayşe Öz', language: null, cover: '/r/kapak.jpg', chapters: 'auto' };
    expect(chosen()).toEqual(first);
    await user.click(await screen.findByRole('button', { name: 'Start over' }));
    await user.click(epub());
    expect(chosen()).toEqual(first);
    expect(mocks.createEbook).toHaveBeenCalledTimes(2);

    // Yeniden eklenen belgenin yazarı değişmiş olabilir: eskisi habersizce yazılmaz.
    await act(async () => drop({ type: 'drop', paths: [PATH] }));
    await user.click(epub());
    expect(chosen()).toEqual({ ...first, author: null });
    expect(mocks.convert).not.toHaveBeenCalled();
  });

  it('uses the choices for books made together and by a profile', async () => {
    mocks.convert.mockReturnValue(new Promise(() => {}));
    const profile = { id: 'p', name: 'P', targets: { document: 'epub' as const }, maxBytes: null, outputDir: null };
    for (const button of [/^EPUB$/, /^Apply profile/]) {
      vi.clearAllMocks();
      const user = await start(settings({ profiles: [profile], activeProfile: 'p' }), [PATH, '/b/ikinci.docx']);
      const d = await openDialog(user);
      await user.click(d.layout('One piece'));
      await user.keyboard('{Escape}');
      await user.click(screen.getAllByRole('button', { name: button })[0]);
      expect(mocks.createEbook.mock.calls.map((c) => [c[1], c[2].chapters])).toEqual([[PATH, 'single']]);
      expect(mocks.convert.mock.calls.map((c) => c[1])).toEqual(['/b/ikinci.docx']);
      cleanup();
    }
  });

  it('forgets a cover that was removed before the window was closed', async () => {
    const user = await start();
    let d = await openDialog(user);
    await act(async () => drop({ type: 'drop', paths: ['/r/kapak.jpg'] }));
    await user.keyboard('{Escape}');
    d = await openDialog(user);
    await user.click(d.button('Remove'));
    await user.keyboard('{Escape}');
    expect(gear()).toHaveAttribute('title', 'E-book settings: title, author, cover, chapters');
    await user.click(screen.getByRole('button', { name: 'EPUB' }));
    expect(mocks.createEbook.mock.lastCall![2]).toEqual({ title: null, author: 'Ayşe Öz', language: null, cover: null, chapters: 'auto' });
  });

  it('keeps what was typed after a slip outside, but not after "Cancel"', async () => {
    const user = await start();
    let d = await openDialog(user);
    await user.clear(d.title());
    await user.type(d.title(), 'Yarım Kalan');
    await act(async () => drop({ type: 'drop', paths: ['/r/kapak.jpg'] }));
    // Pencerenin dışına tıklama.
    await user.click(d.dialog.parentElement!);
    expect(screen.queryByRole('dialog')).toBeNull();
    d = await openDialog(user);
    expect(d.title()).toHaveValue('Yarım Kalan');
    expect(d.dialog.querySelector('img')).not.toBeNull();
    expect(mocks.createEbook).not.toHaveBeenCalled();

    await user.type(d.title(), '!');
    await user.click(d.button('Cancel'));
    d = await openDialog(user);
    expect(d.title()).toHaveValue('Yarım Kalan');
  });

  it('keeps what was typed while the document was still being read', async () => {
    let ready!: (p: EbookPreview) => void;
    mocks.ebookPreview.mockReturnValue(new Promise<EbookPreview>((r) => (ready = r)));
    const user = await start();
    const d = await openDialog(user);
    expect(within(d.dialog).getByText('Reading the document…')).toBeInTheDocument();
    expect(d.title()).toHaveValue('hikaye');
    await user.type(d.author(), 'Ben');
    await act(async () => ready(preview()));
    expect(d.author()).toHaveValue('Ben');
    expect(d.title()).toHaveValue('Kayıp Şehir');
  });

  it("does not pass the file name off as a title when created early", async () => {
    mocks.ebookPreview.mockReturnValue(new Promise(() => {}));
    const user = await start();
    const d = await openDialog(user);
    await user.click(d.button('Create e-book'));
    expect(mocks.createEbook.mock.lastCall![2]).toMatchObject({ title: null, author: null, language: null });
  });

  it('explains an unreadable document and creates nothing', async () => {
    mocks.ebookPreview.mockRejectedValue('encrypted');
    const user = await start();
    const d = await openDialog(user);
    expect(within(d.dialog).getByRole('alert')).toHaveTextContent('The file is password protected.');
    expect(d.button('Create e-book')).toBeDisabled();
    // Alanda Enter da göndermez.
    act(() => d.dialog.querySelector('form')!.requestSubmit());
    expect(mocks.createEbook).not.toHaveBeenCalled();
    await user.click(d.button('Cancel'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(gear()).toHaveFocus();
  });

  it('has its own hint for what is missing from a book', async () => {
    mocks.createEbook.mockResolvedValue({ files: ['/b/hikaye.epub'], dir: null, notes: ['equation'] });
    mocks.convert.mockResolvedValue({ files: ['/b/hikaye.epub'], dir: null, notes: ['equation'] });
    const user = await start(settings(), [PATH, '/b/ikinci.docx']);
    await user.click(screen.getAllByRole('button', { name: 'EPUB' })[1]);
    const d = await openDialog(user);
    await user.click(d.button('Create e-book'));
    const lost = await screen.findAllByTitle(/^Different or missing: equation layout/);
    expect(lost.map((e) => e.title)).toEqual(Array(2).fill(`Different or missing: equation layout\n${en.ebook.notesHint}`));
  });

  it('offers no retry when the cover file is gone', async () => {
    mocks.createEbook.mockRejectedValue('cover');
    const user = await start();
    const d = await openDialog(user);
    await user.click(d.button('Create e-book'));
    expect(await screen.findByText(/^The cover picture couldn't be opened/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Start over' })).toBeInTheDocument();
  });

  it('speaks Turkish', async () => {
    const user = await start(settings({ language: 'tr' }));
    await user.click(screen.getByRole('button', { name: 'E-kitap ayarları' }));
    await act(async () => {});
    const dialog = screen.getByRole('dialog', { name: 'E-kitap ayarları' });
    expect(within(dialog).getByText('2 bölüm')).toBeInTheDocument();
    expect(within(dialog).getByRole('combobox', { name: 'Kitabın dili' })).toHaveDisplayValue('Türkçe');
    expect(within(dialog).getByRole('button', { name: 'E-kitap oluştur' })).toBeEnabled();
  });
});
