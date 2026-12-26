import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { parseMb } from './features/convert/format';
import i18n from './i18n';
import type { CompressResult, FileInfo, Format, JobEvent, JobResult, Settings } from './lib/ipc';

const mocks = vi.hoisted(() => ({
  inspect: vi.fn(),
  thumbnail: vi.fn(),
  convert: vi.fn(),
  compress: vi.fn(),
  cancel: vi.fn(),
  pickFiles: vi.fn(),
  pickFolder: vi.fn(),
  reveal: vi.fn(),
  onDrop: vi.fn(),
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  scanSystem: vi.fn(),
  gpuStatus: vi.fn(),
  appVersion: vi.fn(),
  openSupportLink: vi.fn(),
  openh264Status: vi.fn(),
  openh264Download: vi.fn(),
  openh264Cancel: vi.fn(),
  openh264SetEnabled: vi.fn(),
  openh264Remove: vi.fn(),
  openh264License: vi.fn(),
}));

vi.mock('./lib/ipc', () => ({ api: mocks, OPENH264_NOTICE: 'OpenH264 Video Codec provided by Cisco Systems, Inc.' }));

import App from './App';

const png = (path: string): FileInfo => ({
  path,
  name: path.split('/').pop()!,
  size: 2_400_000,
  format: 'png',
  label: 'PNG',
  kind: 'image',
  extMismatch: false,
  targets: [
    { format: 'jpeg', label: 'JPG', top: true },
    { format: 'webp', label: 'WEBP', top: true },
    { format: 'pdf', label: 'PDF', top: true },
    { format: 'ico', label: 'ICO', top: false },
  ],
  error: null,
});

const mp4 = (path: string): FileInfo => ({
  ...png(path),
  format: 'mp4',
  label: 'MP4',
  kind: 'video',
  targets: [{ format: 'webm', label: 'WEBM', top: true }],
});

const webm = (path: string): FileInfo => ({
  ...mp4(path),
  format: 'webm',
  label: 'WEBM',
  targets: [{ format: 'mp4', label: 'MP4', top: true }],
});

const flac = (path: string): FileInfo => ({
  ...png(path),
  format: 'flac',
  label: 'FLAC',
  kind: 'audio',
  targets: [
    { format: 'mp3', label: 'MP3', top: true },
    { format: 'wav', label: 'WAV', top: true },
  ],
});

const subtitle = (path: string, label: string): FileInfo => ({
  ...png(path),
  format: label.toLowerCase() as Format,
  label,
  kind: 'subtitle',
  targets: [{ format: 'vtt', label: 'VTT', top: true }],
});

const unknown = (path: string): FileInfo => ({
  ...png(path),
  format: null,
  label: null,
  kind: null,
  targets: [],
  error: 'unknown',
});

const byExt = (p: string) =>
  p.endsWith('.mp4') ? mp4(p) : p.endsWith('.webm') ? webm(p) : p.endsWith('.flac') ? flac(p) : p.endsWith('.xyz') ? unknown(p) : png(p);

const configured = (over: Partial<Settings> = {}): Settings => ({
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

let dropHandler: ((e: unknown) => void) | undefined;

beforeEach(() => {
  vi.resetAllMocks();
  mocks.onDrop.mockImplementation(async (h: (e: unknown) => void) => {
    dropHandler = h;
    return () => {};
  });
  mocks.inspect.mockImplementation(async (paths: string[]) => paths.map(byExt));
  mocks.gpuStatus.mockResolvedValue({ available: false });
  mocks.appVersion.mockResolvedValue('0.1.0');
  mocks.openSupportLink.mockResolvedValue(undefined);
  mocks.cancel.mockResolvedValue(undefined);
  mocks.getSettings.mockResolvedValue(configured());
  mocks.saveSettings.mockImplementation(async (s: Settings) => s);
  mocks.openh264Status.mockResolvedValue({
    state: 'notInstalled',
    enabled: false,
    version: null,
    availableVersion: '2.7.0',
    lastError: null,
  });
});

afterEach(() => {
  // İsteğe bağlı bileşen hiçbir akışta kendiliğinden indirilmez.
  expect(mocks.openh264Download).not.toHaveBeenCalled();
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

/** Uygulamayı açar, ayarların yüklenmesini bekler. */
async function open(settings?: Settings) {
  if (settings) mocks.getSettings.mockResolvedValue(settings);
  const user = userEvent.setup();
  render(<App />);
  await act(async () => {});
  return user;
}

async function addFiles(user: ReturnType<typeof userEvent.setup>, paths: string[]) {
  mocks.pickFiles.mockResolvedValue(paths);
  await user.click(screen.getAllByRole('button', { name: /^(Choose files|Dosya seç)$/ })[0]);
  await screen.findByText(paths[0].split('/').pop()!);
}

describe('App', () => {
  it('changes the look at once and saves it', async () => {
    const user = await open();
    expect(document.documentElement.dataset.look).toBe('folder');
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const looks = screen.getByRole('radiogroup', { name: 'Appearance' });
    expect(within(looks).getByRole('radio', { name: 'Folders' })).toBeChecked();
    for (const [name, look] of [['Dial', 'dial'], ['Plain', 'plain'], ['Folders', 'folder']]) {
      await user.click(within(looks).getByRole('radio', { name }));
      expect(document.documentElement.dataset.look).toBe(look);
      expect(mocks.saveSettings.mock.lastCall![0].look).toBe(look);
      expect(within(looks).getByRole('radio', { name })).toBeChecked();
    }
  });

  it('shows every category before import, isolates GIFs and restores all files when hidden', async () => {
    const user = await open();
    expect(screen.getAllByRole('tab').map((t) => t.title)).toEqual(['All', 'Images', 'Video', 'Audio', 'Subtitles', 'PDF', 'Documents', 'GIF']);
    await user.click(screen.getByRole('tab', { name: /^GIF/ }));
    expect(screen.getByRole('heading', { name: /GIF/ })).toBeInTheDocument();
    mocks.inspect.mockResolvedValueOnce([{ ...png('/a.gif'), format: 'gif', label: 'GIF' }, png('/b.png')]);
    await addFiles(user, ['/a.gif', '/b.png']);
    await user.click(screen.getByRole('tab', { name: /^GIF/ }));
    expect(screen.queryByText('b.png')).toBeNull();
    await user.click(screen.getByRole('tab', { name: /^Images/ }));
    expect(screen.queryByText('a.gif')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.click(screen.getByRole('switch', { name: 'Show category tabs' }));
    expect(mocks.saveSettings.mock.lastCall![0].hideCategoryTabs).toBe(true);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('tablist')).toBeNull();
    expect(screen.getByText('a.gif')).toBeInTheDocument();
    expect(screen.getByText('b.png')).toBeInTheDocument();
  });

  it('rewrites a subtitle with old letters in its own format', async () => {
    const user = await open();
    const target = (format: string, label: string) => ({ format, label, top: true });
    const film = { ...png('/film.srt'), format: 'srt', label: 'SRT', kind: 'subtitle', targets: [target('srt', 'SRT (UTF-8)'), target('vtt', 'VTT')] };
    mocks.inspect.mockResolvedValueOnce([film]);
    mocks.convert.mockResolvedValue({ files: ['/film (1).srt'], dir: null, notes: ['styling'] });
    await addFiles(user, ['/film.srt']);
    await user.click(screen.getByRole('tab', { name: /^Subtitles/ }));
    await user.click(screen.getByRole('button', { name: 'SRT (UTF-8)' }));
    expect(mocks.convert.mock.lastCall!.slice(1, 3)).toEqual(['/film.srt', 'srt']);
    expect(await screen.findByText(/film \(1\)\.srt/)).toBeInTheDocument();
  });

  it('picks a file, converts it with one click and shows where it went', async () => {
    const user = await open();
    let finish!: (r: JobResult) => void;
    let progress!: (p: number) => void;
    mocks.convert.mockImplementation(
      (_id: string, _path: string, _t: string, _out: string | null, onProgress: (p: number) => void) => {
        progress = onProgress;
        return new Promise<JobResult>((r) => (finish = r));
      },
    );

    await addFiles(user, ['/p/a.png']);
    expect(screen.getByText('2.4 MB')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'JPG' }));
    expect(mocks.convert).toHaveBeenCalledWith(expect.any(String), '/p/a.png', 'jpeg', null, expect.any(Function));

    act(() => progress(0.42));
    const bar = screen.getByRole('progressbar', { name: 'Converting to JPG… 42%' });
    expect(bar).toHaveAttribute('aria-valuenow', '42');
    expect(screen.getByText('Converting to JPG')).toBeInTheDocument();
    expect(screen.getByText('42%')).toBeInTheDocument();

    await act(async () => finish({ files: ['/p/a.jpg'], dir: null }));
    expect(screen.getByText('Saved as a.jpg')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Show in folder' }));
    expect(mocks.reveal).toHaveBeenCalledWith('/p/a.jpg');
  });

  it('tells a running video job from a waiting one and shows time left on long jobs', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, now: 1_000_000 });
    try {
      const user = await open(configured({ perf: { level: 'low', configured: true, jobs: 1, compressSeconds: 5 } }));
      const progress: ((p: number) => void)[] = [];
      mocks.convert.mockImplementation(
        (_id: string, _path: string, _t: string, _out: string | null, onProgress: (p: number) => void) => {
          progress.push(onProgress);
          return new Promise<JobResult>(() => {});
        },
      );
      await addFiles(user, ['/v/a.mp4', '/v/b.mp4']);
      await user.click(within(screen.getByRole('group', { name: 'Video: convert all to' })).getByRole('button', { name: 'WEBM' }));

      // Tek iş hakkı: ilki çalışıyor ama henüz olay yok (ön okuma), ikincisi sırada.
      const [a, b] = screen.getAllByRole('progressbar').filter((el) => el.closest('li'));
      expect(a).toHaveAttribute('data-mode', 'indeterminate');
      expect(b).toHaveAttribute('data-mode', 'waiting');
      expect(within(a.closest('li')!).getByText('Converting to WEBM')).toBeInTheDocument();
      expect(within(b.closest('li')!).getByText('Waiting…')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Cancel a.mp4' })).toBeInTheDocument();

      // Arka uç iş sınırından geçen işe hemen 0 gönderir: iş çalışıyor ama henüz gerçek ilerleme
      // yok (ön okuma, palet geçişi), çubuk belirsiz kalır, "Hâlâ çalışıyor" görünmez.
      act(() => progress[0](0));
      await act(async () => vi.advanceTimersByTime(6000));
      expect(a).toHaveAttribute('data-mode', 'indeterminate');
      expect(within(a.closest('li')!).getByText(/Preparing…/)).toBeInTheDocument();
      expect(within(a.closest('li')!).queryByText(/Still working…/)).toBeNull();

      // Uzun iş: saniyede %2.
      for (let s = 0; s <= 12; s += 1) {
        act(() => progress[0](0.05 + s * 0.02));
        await act(async () => vi.advanceTimersByTime(1000));
      }
      expect(a).toHaveAttribute('data-mode', 'determinate');
      // 0,29'dan sonra kalan 0,71 / 0,02 ≈ 35,5 sn; gösterim 5 sn'lik adımlarla yukarı yuvarlanır
      // (35 ya da 40, saat tıkının olaylara göre evresine bağlı). Geçen süre başlangıç olayından
      // (6 sn hazırlık + 13 sn).
      expect(within(a.closest('li')!).getByText(/^0:1\d · About (35|40) s left$/)).toBeInTheDocument();

      // Olaylar kesilirse tahmin yerine "Hâlâ çalışıyor".
      await act(async () => vi.advanceTimersByTime(8000));
      expect(within(a.closest('li')!).getByText(/Still working…/)).toBeInTheDocument();

      // Toplu işin genel ilerlemesi ve hepsini iptal.
      expect(screen.getByText(/^0 of 2 done · /)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: 'Cancel all' }));
      expect(mocks.cancel).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each([
    ['en', 'Waiting for the GPU…', 'Cancel a.webm'],
    ['tr', 'Ekran kartı sırası bekleniyor…', 'a.webm dönüşümünü iptal et'],
  ] as const)('shows a job waiting for the GPU as waiting, without a dialog (%s)', async (language, text, cancelName) => {
    const user = await open(configured({ language }));
    let event!: (e: JobEvent) => void;
    mocks.convert.mockImplementation(
      (_id: string, _path: string, _t: string, _out: string | null, onEvent: (e: JobEvent) => void) => {
        event = onEvent;
        return new Promise<JobResult>(() => {});
      },
    );
    await addFiles(user, ['/v/a.webm']);
    await user.click(screen.getByRole('button', { name: 'MP4' }));
    act(() => event(0));
    act(() => event(0.05));
    act(() => event('gpuWaiting'));
    const bar = screen.getAllByRole('progressbar').find((el) => el.closest('li'))!;
    expect(bar).toHaveAttribute('data-mode', 'waiting');
    expect(bar).not.toHaveAttribute('aria-valuenow');
    const row = within(bar.closest('li')!);
    expect(row.getByText(text)).toBeInTheDocument();
    expect(row.queryByText(/%/)).toBeNull();
    expect(row.getByRole('button', { name: cancelName })).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).toBeNull();
    act(() => event(0));
    expect(row.queryByText(text)).toBeNull();
    expect(bar).toHaveAttribute('data-mode', 'indeterminate');
    await user.click(row.getByRole('button', { name: cancelName }));
    expect(mocks.cancel).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['hdr', mp4('/v/a.mp4'), 'WEBM', /HDR format that can't be converted/],
    ['noSubtitles', subtitle('/s/a.srt', 'SRT'), 'VTT', 'This file contains no subtitles.'],
    ['noTimes', subtitle('/s/a.txt', 'TXT'), 'VTT', /This text has no times/],
  ])('does not offer to retry errors that come from the file itself (%s)', async (code, info, target, message) => {
    const user = await open();
    mocks.inspect.mockResolvedValue([info]);
    mocks.convert.mockRejectedValueOnce(code);
    await addFiles(user, [info.path]);
    await user.click(screen.getByRole('button', { name: target }));
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Start over' })).toBeInTheDocument();
  });

  it('offers the less common targets in the more menu', async () => {
    const user = await open();
    mocks.convert.mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png']);
    expect(screen.queryByRole('menuitem', { name: 'ICO' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'More formats' }));
    await user.click(screen.getByRole('menuitem', { name: 'ICO' }));
    expect(mocks.convert).toHaveBeenCalledWith(expect.any(String), '/p/a.png', 'ico', null, expect.any(Function));
  });

  it('shows a readable error and retries', async () => {
    const user = await open();
    mocks.convert.mockRejectedValueOnce('readOnly').mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png']);
    await user.click(screen.getByRole('button', { name: 'JPG' }));
    expect(await screen.findByText('No permission to save in this location.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(mocks.convert).toHaveBeenCalledTimes(2);
  });

  it('accepts dropped files and converts a whole kind at once', async () => {
    const user = await open();
    mocks.convert.mockReturnValue(new Promise(() => {}));
    act(() => dropHandler?.({ type: 'over' }));
    expect(screen.getByText('Drop to add')).toBeInTheDocument();
    await act(async () => dropHandler?.({ type: 'drop', paths: ['/p/a.png', '/p/b.png', '/p/c.flac'] }));
    expect(screen.queryByText('Drop to add')).toBeNull();

    const bulk = screen.getByRole('group', { name: 'Images: convert all to' });
    await user.click(within(bulk).getByRole('button', { name: 'WEBP' }));
    expect(mocks.convert.mock.calls.map((c) => [c[1], c[2]])).toEqual([
      ['/p/a.png', 'webp'],
      ['/p/b.png', 'webp'],
    ]);
  });

  it('explains files that cannot be converted yet', async () => {
    const user = await open();
    mocks.inspect.mockResolvedValue([{ ...mp4('/p/film.mov'), targets: [], error: 'notYet' }]);
    await addFiles(user, ['/p/film.mov']);
    expect(screen.getByText("MP4 files can't be converted yet.")).toBeInTheDocument();
  });

  it('keeps the hidden button names of a narrow window inside the scrolled list', async () => {
    const user = await open();
    await addFiles(user, ['/a/x.png']);
    // Yerleşim burada hesaplanmaz; sr-only yazıyı içinde tutan, kaydırılan alanın konumlanmış olmasıdır.
    const list = document.getElementById('tab-panel')!;
    expect(list.querySelector('.max-sm\\:sr-only')).toBeInTheDocument();
    expect(list).toHaveClass('relative', 'overflow-y-auto');
  });

  it('shortens the label of the bulk buttons in a narrow window', async () => {
    const user = await open();
    await addFiles(user, ['/a/x.png', '/a/y.png']);
    expect(await screen.findByText('All 2 to')).toHaveClass('max-sm:hidden');
    expect(screen.getByText('All to')).toHaveClass('sm:hidden');
  });

  it('sorts files into tabs by kind; unrecognised files only show in All', async () => {
    const user = await open();
    await addFiles(user, ['/p/a.png', '/p/b.png', '/p/v.mp4', '/p/s.flac', '/p/x.xyz']);

    const tabs = screen.getByRole('tablist');
    const tab = (name: RegExp) => within(tabs).getByRole('tab', { name });
    expect(tab(/^All/)).toHaveTextContent('5');
    expect(tab(/^Images/)).toHaveTextContent('2');
    expect(tab(/^Video/)).toHaveTextContent('1');
    expect(tab(/^Audio/)).toHaveTextContent('1');
    expect(tab(/^PDF/)).toHaveTextContent('0');
    expect(tab(/^All/)).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('x.xyz')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Unrecognised' })).toBeInTheDocument();

    await user.click(tab(/^Video/));
    expect(tab(/^Video/)).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('v.mp4')).toBeInTheDocument();
    expect(screen.queryByText('a.png')).toBeNull();
    expect(screen.queryByText('x.xyz')).toBeNull();

    // Boş sekme de tıklanabilir.
    await user.click(tab(/^PDF/));
    expect(screen.getByText(/No files of this type yet/)).toBeInTheDocument();
  });

  it('compresses an image and shows before → after with the method', async () => {
    const user = await open();
    let finish!: (r: CompressResult) => void;
    mocks.compress.mockReturnValue(new Promise<CompressResult>((r) => (finish = r)));
    await addFiles(user, ['/p/a.png']);

    await user.click(screen.getByRole('button', { name: 'Compress' }));
    await user.click(within(screen.getByRole('dialog', { name: 'Maximum file size' })).getByRole('button', { name: '2 MB' }));
    expect(mocks.compress).toHaveBeenCalledWith(expect.any(String), '/p/a.png', 2_000_000, null, null, expect.any(Function));

    await act(async () => finish({ file: '/p/a (1).png', before: 2_400_000, after: 1_870_000, method: 'lossy' }));
    expect(screen.getByText('a (1).png · 2.4 MB → 1.9 MB')).toBeInTheDocument();
    expect(screen.getByText('Lower quality')).toBeInTheDocument();
  });

  it('validates a custom size', async () => {
    const user = await open();
    mocks.compress.mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png']);
    await user.click(screen.getByRole('button', { name: 'Compress' }));
    const menu = screen.getByRole('dialog', { name: 'Maximum file size' });
    await user.type(within(menu).getByPlaceholderText('Other size'), 'abc{Enter}');
    expect(within(menu).getByRole('alert')).toHaveTextContent('Enter a size between');
    expect(mocks.compress).not.toHaveBeenCalled();
    const input = within(menu).getByPlaceholderText('Other size');
    await user.clear(input);
    await user.type(input, '1,5{Enter}');
    expect(mocks.compress).toHaveBeenCalledWith(expect.any(String), '/p/a.png', 1_500_000, null, null, expect.any(Function));
  });

  it('offers JPG when the size cannot be reached in the original format', async () => {
    const user = await open();
    mocks.compress.mockRejectedValueOnce('cannotReach').mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/big.png']);
    await user.click(screen.getByRole('button', { name: 'Compress' }));
    await user.click(screen.getByRole('button', { name: '1 MB' }));
    expect(await screen.findByText("Won't fit under 1 MB as PNG")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Compress as JPG' }));
    expect(mocks.compress).toHaveBeenLastCalledWith(expect.any(String), '/p/big.png', 1_000_000, 'jpeg', null, expect.any(Function));
  });

  it('shows an already small file as a note, not an error', async () => {
    const user = await open();
    mocks.compress.mockRejectedValue('alreadySmall');
    await addFiles(user, ['/p/a.png']);
    await user.click(screen.getByRole('button', { name: 'Compress' }));
    await user.click(screen.getByRole('button', { name: '5 MB' }));
    const note = await screen.findByText('Already under 5 MB, nothing to do');
    expect(note.closest('p')).not.toHaveClass('text-danger');
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
  });

  it('compresses every image at once from the image bar', async () => {
    const user = await open();
    mocks.compress.mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png', '/p/b.png', '/p/s.flac']);
    const images = screen.getByRole('region', { name: 'Images' });
    const header = within(images).getAllByRole('button', { name: 'Compress' })[0];
    await user.click(header);
    await user.click(screen.getByRole('button', { name: '2 MB' }));
    expect(mocks.compress.mock.calls.map((c) => c[1])).toEqual(['/p/a.png', '/p/b.png']);
  });

  it('saves into the chosen folder; an active profile folder wins', async () => {
    const user = await open(configured({ outputDir: '/out' }));
    mocks.convert.mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png']);
    expect(screen.getByRole('button', { name: /…\/out|\/out/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'JPG' }));
    expect(mocks.convert).toHaveBeenLastCalledWith(expect.any(String), '/p/a.png', 'jpeg', '/out', expect.any(Function));
  });

  it('uses the active profile folder and starts every idle file with Apply profile', async () => {
    const profile = {
      id: 'web',
      name: 'Web',
      targets: { image: 'webp' as const, audio: 'mp3' as const },
      maxBytes: 2_000_000,
      outputDir: '/profile/out',
    };
    const user = await open(configured({ outputDir: '/out', profiles: [profile], activeProfile: 'web' }));
    mocks.convert.mockReturnValue(new Promise(() => {}));
    mocks.compress.mockReturnValue(new Promise(() => {}));
    await addFiles(user, ['/p/a.png', '/p/b.png', '/p/s.flac', '/p/v.mp4']);

    // Profilin resim hedefi toplu şeritte öne çıkar.
    const bulk = screen.getByRole('group', { name: 'Images: convert all to' });
    expect(within(bulk).getByRole('button', { name: 'WEBP' })).toHaveAttribute('aria-current', 'true');

    await user.click(screen.getByRole('button', { name: 'Apply profile (3)' }));
    expect(mocks.compress.mock.calls.map((c) => c.slice(1, 5))).toEqual([
      ['/p/a.png', 2_000_000, 'webp', '/profile/out'],
      ['/p/b.png', 2_000_000, 'webp', '/profile/out'],
    ]);
    expect(mocks.convert.mock.calls.map((c) => c.slice(1, 4))).toEqual([['/p/s.flac', 'mp3', '/profile/out']]);
    // Videonun profil hedefi yok: boşta kalır.
    expect(screen.queryByRole('button', { name: /Apply profile/ })).toBeNull();
  });

  it('selects a profile from the header', async () => {
    const profile = { id: 'web', name: 'Web', targets: {}, maxBytes: null, outputDir: null };
    const user = await open(configured({ profiles: [profile] }));
    await user.click(screen.getByRole('button', { name: /Profile\s*None/ }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Web' }));
    expect(mocks.saveSettings).toHaveBeenLastCalledWith(expect.objectContaining({ activeProfile: 'web' }));
    expect(screen.getByRole('button', { name: /Profile\s*Web/ })).toBeInTheDocument();
  });

  it('shows a document target of an old profile that never worked as no conversion', async () => {
    const profile = { id: 'p', name: 'P', targets: { document: 'docx' as const }, maxBytes: null, outputDir: null };
    const user = await open(configured({ profiles: [profile] }));
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const target = within(screen.getByRole('group', { name: 'P' })).getByLabelText<HTMLSelectElement>('Documents');
    expect([...target.options].map((o) => o.text)).toEqual(["Don't convert", 'PDF', 'EPUB']);
    expect(target.selectedOptions[0].text).toBe("Don't convert");
  });

  it('changes the language and adds a profile in settings', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = screen.getByRole('dialog', { name: 'Settings' });
    await user.click(within(panel).getByRole('radio', { name: 'Türkçe' }));
    expect(mocks.saveSettings).toHaveBeenLastCalledWith(expect.objectContaining({ language: 'tr' }));
    const tr = await screen.findByRole('dialog', { name: 'Ayarlar' });

    await user.click(within(tr).getByRole('button', { name: 'Profil ekle' }));
    expect(mocks.saveSettings).toHaveBeenLastCalledWith(
      expect.objectContaining({ profiles: [expect.objectContaining({ name: 'Profil 1', targets: {} })] }),
    );
    const editor = within(tr).getByRole('group', { name: 'Profil 1' });
    await user.selectOptions(within(editor).getByRole('combobox', { name: 'Resimler' }), 'webp');
    expect(mocks.saveSettings.mock.lastCall![0].profiles[0].targets).toEqual({ image: 'webp' });
  });

  it('chooses an output folder from the footer', async () => {
    const user = await open();
    mocks.pickFolder.mockResolvedValue('/example/files/Converted');
    await user.click(screen.getByRole('button', { name: /Next to the original/ }));
    await user.click(screen.getByRole('menuitem', { name: 'Choose folder…' }));
    await act(async () => {});
    expect(mocks.saveSettings).toHaveBeenLastCalledWith(expect.objectContaining({ outputDir: '/example/files/Converted' }));
  });

  it('shows the video encoder only in settings and saves the video preference', async () => {
    mocks.gpuStatus.mockResolvedValue({ available: true, name: 'Example GPU', api: 'nvenc' });
    const user = await open();
    expect(mocks.gpuStatus).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    expect(await screen.findByText('Available: Example GPU (NVENC)')).toBeInTheDocument();
    const group = within(screen.getByRole('radiogroup', { name: 'GPU acceleration (video)' }));
    expect(group.getByRole('radio', { name: 'Automatic' })).toHaveAttribute('aria-checked', 'true');
    for (const name of ['On', 'Off']) {
      await user.click(group.getByRole('radio', { name }));
      expect(mocks.saveSettings.mock.lastCall![0].hwVideo).toBe(name.toLowerCase());
    }
    expect(mocks.gpuStatus).toHaveBeenCalledTimes(1);
  });

  it('says the GPU is in use instead of missing when it could not be checked', async () => {
    mocks.gpuStatus.mockResolvedValue({ available: false, busy: true });
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    expect(await screen.findByText(/^In use by another job right now/)).toBeInTheDocument();
  });

  it('keeps the CPU fallback visible if probing fails', async () => {
    mocks.gpuStatus.mockRejectedValue(new Error('probe failed'));
    const user = await open(configured({ language: 'tr', hwVideo: 'on' }));
    await user.click(screen.getByRole('button', { name: 'Ayarlar' }));
    expect(await screen.findByText('Bulunamadı, işlemci kullanılıyor.')).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Açık' })).toHaveAttribute('aria-checked', 'true');
  });

  it('switches performance level and reveals advanced options', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = screen.getByRole('dialog', { name: 'Settings' });
    await user.click(within(panel).getByRole('radio', { name: 'High' }));
    expect(mocks.saveSettings.mock.lastCall![0].perf).toMatchObject({ level: 'high', configured: true, compressSeconds: 30 });
    expect(within(panel).queryByRole('slider')).toBeNull();
    await user.click(within(panel).getByRole('switch', { name: 'Advanced mode' }));
    expect(within(panel).getByRole('slider')).toBeInTheDocument();
  });

  it('removes photo location by default; keeping it is an advanced-mode choice', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = screen.getByRole('dialog', { name: 'Settings' });
    const keep = { name: 'Keep location and device info' };
    expect(within(panel).queryByRole('switch', keep)).toBeNull();
    await user.click(within(panel).getByRole('switch', { name: 'Advanced mode' }));
    const sw = within(panel).getByRole('switch', keep);
    expect(sw).toHaveAttribute('aria-checked', 'false');
    expect(
      within(panel).getByText(/leaves location, device, dates, author and other tags out of converted photos, videos and audio \(including cover art\) and PDFs that are compressed/),
    ).toBeInTheDocument();
    await user.click(sw);
    expect(mocks.saveSettings.mock.lastCall![0]).toMatchObject({ advanced: true, keepMetadata: true });
    expect(within(panel).getByRole('switch', keep)).toHaveAttribute('aria-checked', 'true');
  });

  it('says in Turkish that turning the option on copies location to the output', async () => {
    const user = await open(configured({ language: 'tr', advanced: true }));
    await user.click(screen.getByRole('button', { name: 'Ayarlar' }));
    const sw = within(screen.getByRole('dialog')).getByRole('switch', { name: 'Konum ve cihaz bilgilerini çıktıya aktar' });
    expect(sw).toHaveAttribute('aria-checked', 'false');
    await user.click(sw);
    expect(mocks.saveSettings.mock.lastCall![0].keepMetadata).toBe(true);
  });

  it('shows About & Support links with version and opens only allowlisted links', async () => {
    mocks.appVersion.mockResolvedValue('0.1.0');
    mocks.openSupportLink.mockResolvedValue(undefined);
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = screen.getByRole('dialog', { name: 'Settings' });
    expect(await within(panel).findByText(/v0\.1\.0/)).toBeInTheDocument();
    await user.click(within(panel).getByRole('button', { name: 'Check for updates' }));
    await user.click(within(panel).getByRole('button', { name: 'Send feedback / report bug' }));
    await user.click(within(panel).getByRole('button', { name: 'Third-party licenses' }));
    expect(mocks.openSupportLink.mock.calls).toEqual([['releases'], ['issues'], ['licenses']]);
  });
});

describe.each(['tr', 'en'] as const)('profile size limit (%s)', (language) => {
  async function editLimits(...limits: number[]) {
    const profiles = limits.map((maxBytes, i) => ({
      id: String(i), name: `P${i}`, targets: {}, maxBytes, outputDir: null,
    }));
    const user = await open(configured({ language, profiles }));
    await user.click(screen.getByRole('button', { name: i18n.t('settings.title') }));
    const inputs = screen.getAllByPlaceholderText<HTMLInputElement>(i18n.t('settings.profiles.noLimit'));
    return { user, inputs };
  }

  it('round-trips the displayed MB text down to the byte without grouping', async () => {
    const limits = [1e9, 1e10, 1_234_567, 1_500_000, 50_000];
    const { inputs } = await editLimits(...limits);
    expect(inputs.map((input) => parseMb(input.value))).toEqual(limits);
    expect(inputs[0]).toHaveValue('1000');
    expect(inputs[1]).toHaveValue('10000');
  });

  it('does not save an untouched 1000 MB limit on blur or Enter', async () => {
    const { user, inputs } = await editLimits(1e9);
    await user.click(inputs[0]);
    await user.tab();
    await user.click(inputs[0]);
    await user.keyboard('{Enter}');
    expect(mocks.saveSettings).not.toHaveBeenCalled();
  });

  it('saves a manually entered decimal limit in bytes', async () => {
    const { user, inputs } = await editLimits(1e9);
    await user.clear(inputs[0]);
    await user.type(inputs[0], language === 'tr' ? '1,5' : '1.5');
    await user.tab();
    expect(mocks.saveSettings.mock.lastCall![0].profiles[0].maxBytes).toBe(1_500_000);
  });
});

it.each([
  ['tr', 'Resimler atlanacak. PDF hedefi için boyut sınırını kaldırın.'],
  ['en', 'Images will be skipped. Remove the size limit to use PDF.'],
] as const)('warns about an incompatible profile target only with a size limit (%s)', async (language, warning) => {
  const profile = { id: 'p', name: 'P', targets: { image: 'pdf' as const }, maxBytes: 2_000_000, outputDir: null };
  const user = await open(configured({ language, profiles: [profile] }));
  await user.click(screen.getByRole('button', { name: i18n.t('settings.title') }));
  const editor = within(screen.getByRole('group', { name: 'P' }));
  const target = editor.getByRole('combobox', { name: i18n.t('kinds.image') });
  expect(editor.getByRole('alert')).toHaveTextContent(warning);
  await user.selectOptions(target, 'webp');
  expect(editor.queryByRole('alert')).toBeNull();
  await user.selectOptions(target, 'pdf');
  expect(editor.getByRole('alert')).toHaveTextContent(warning);
  await user.clear(editor.getByPlaceholderText(i18n.t('settings.profiles.noLimit')));
  await user.tab();
  expect(editor.queryByRole('alert')).toBeNull();
});

function pendingSave() {
  let resolve!: (s: Settings) => void;
  let reject!: (code: string) => void;
  const promise = new Promise<Settings>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  mocks.saveSettings.mockReturnValueOnce(promise);
  return { resolve, reject };
}

describe('settings saves', () => {
  it('restores the confirmed privacy setting and shows the error until a successful save', async () => {
    const user = await open(configured({ advanced: true, keepMetadata: true }));
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = within(screen.getByRole('dialog'));
    const keep = panel.getByRole('switch', { name: 'Keep location and device info' });
    mocks.saveSettings.mockRejectedValueOnce('readOnly');
    await user.click(keep);
    expect(mocks.saveSettings.mock.lastCall![0].keepMetadata).toBe(false);
    expect(keep).toHaveAttribute('aria-checked', 'true');
    expect(panel.getByRole('alert')).toHaveTextContent(i18n.t('errors.readOnly'));
    await user.click(panel.getByRole('button', { name: 'Close settings' }));
    expect(screen.getByRole('alert')).toHaveTextContent(i18n.t('errors.readOnly'));
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.click(screen.getByRole('switch', { name: 'Keep location and device info' }));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('serializes saves and keeps both edits when the first request fails late', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const first = pendingSave();
    const second = pendingSave();
    const advanced = screen.getByRole('switch', { name: 'Advanced mode' });
    await user.click(advanced);
    const keep = screen.getByRole('switch', { name: 'Keep location and device info' });
    await user.click(keep);
    expect(mocks.saveSettings).toHaveBeenCalledTimes(1);
    await act(async () => first.reject('write'));
    expect(mocks.saveSettings).toHaveBeenCalledTimes(2);
    const next = mocks.saveSettings.mock.lastCall![0];
    expect(next).toMatchObject({ advanced: true, keepMetadata: true });
    expect(advanced).toHaveAttribute('aria-checked', 'true');
    expect(keep).toHaveAttribute('aria-checked', 'true');
    await act(async () => second.resolve(next));
    expect(screen.getByRole('switch', { name: 'Keep location and device info' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('rolls back the last failed edit to the preceding server response', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const first = pendingSave();
    mocks.saveSettings.mockRejectedValueOnce('noSpace');
    await user.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await user.click(screen.getByRole('switch', { name: 'Show thumbnails' }));
    const saved = configured({ advanced: true, perf: { ...configured().perf, jobs: 1 } });
    await act(async () => first.resolve(saved));
    expect(screen.getByRole('slider')).toHaveValue('1');
    expect(screen.getByRole('switch', { name: 'Show thumbnails' })).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByRole('alert')).toHaveTextContent(i18n.t('errors.noSpace'));
  });

  it('preserves all queued changes while an earlier request is pending', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const first = pendingSave();
    await user.click(screen.getByRole('switch', { name: 'Advanced mode' }));
    await user.click(screen.getByRole('switch', { name: 'Show thumbnails' }));
    await user.click(screen.getByRole('switch', { name: 'Show category tabs' }));
    expect(mocks.saveSettings).toHaveBeenCalledTimes(1);
    await act(async () => first.resolve(configured({ advanced: true })));
    expect(mocks.saveSettings.mock.lastCall![0]).toMatchObject({
      advanced: true, thumbnails: true, hideCategoryTabs: true,
    });
    expect(screen.getByRole('switch', { name: 'Show category tabs' })).toHaveAttribute('aria-checked', 'false');
  });

  it('restores the language when saving it fails', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const request = pendingSave();
    await user.click(screen.getByRole('radio', { name: 'Türkçe' }));
    expect(i18n.language).toBe('tr');
    await act(async () => request.reject('write'));
    expect(i18n.language).toBe('en');
    expect(screen.getByRole('radio', { name: 'English' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('Settings could not be saved.');
  });
});

describe('first run', () => {
  const fresh = (): Settings => ({ ...configured(), language: null, perf: { level: 'low', configured: false, jobs: 1, compressSeconds: 5 } });

  it('keeps the selected language for the first-run save error', async () => {
    const user = await open(fresh());
    expect(i18n.language).toBe('en');
    await user.click(screen.getByRole('radio', { name: 'Türkçe' }));
    await user.click(screen.getByRole('button', { name: 'Devam' }));
    mocks.saveSettings.mockRejectedValueOnce('write');
    await user.click(screen.getByRole('button', { name: 'Atla' }));
    expect(i18n.language).toBe('tr');
    expect(screen.getByRole('alert')).toHaveTextContent('Ayarlar kaydedilemedi.');
  });

  it('opens the app when the first settings cannot be saved, and says so', async () => {
    const user = await open(fresh());
    const request = pendingSave();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('button', { name: 'Skip' }));
    expect(screen.getByRole('button', { name: 'Skip' })).toBeDisabled();
    await act(async () => request.reject('noSpace'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByRole('alert')).toHaveTextContent('Settings could not be saved. The disk is full.');
    expect(screen.getByRole('button', { name: 'Choose files' })).toBeEnabled();
  });

  it('asks for the language, and skipping the scan picks the low level', async () => {
    const user = await open(fresh());
    const dlg = screen.getByRole('dialog', { name: /Welcome to Pathfinder/ });
    await user.click(within(dlg).getByRole('radio', { name: 'English' }));
    await user.click(within(dlg).getByRole('button', { name: 'Continue' }));
    expect(within(dlg).getByText('Scan your computer?')).toBeInTheDocument();
    await user.click(within(dlg).getByRole('button', { name: 'Skip' }));
    expect(mocks.saveSettings).toHaveBeenCalledWith(
      expect.objectContaining({ language: 'en', perf: { level: 'low', configured: true, jobs: 1, compressSeconds: 5 } }),
    );
    expect(screen.queryByRole('dialog', { name: /Welcome/ })).toBeNull();
  });

  it('scans the computer and confirms the recommended level', async () => {
    const user = await open(fresh());
    mocks.scanSystem.mockResolvedValue({ cores: 8, memoryMb: 16384, benchMs: 620, recommended: 'medium' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('button', { name: 'Scan' }));
    expect(await screen.findByText('Recommended level:')).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: /Medium/ })).toHaveAttribute('aria-checked', 'true');
    await user.click(screen.getByRole('button', { name: 'Start' }));
    expect(mocks.saveSettings).toHaveBeenCalledWith(
      expect.objectContaining({ benchMs: 620, perf: { level: 'medium', configured: true, jobs: 4, compressSeconds: 15 } }),
    );
  });

  it('switches the interface language right away', async () => {
    const user = await open(fresh());
    await user.click(screen.getByRole('radio', { name: 'Türkçe' }));
    expect(screen.getByRole('button', { name: 'Devam' })).toBeInTheDocument();
  });

  it('does not show when settings are complete', async () => {
    await open();
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

it('limits bulk actions to the tab and keeps jobs running across categories', async () => {
  const user = await open();
  mocks.convert.mockImplementation(() => new Promise<JobResult>(() => {}));
  mocks.inspect.mockResolvedValueOnce([png('/a.png'), png('/b.png'), { ...png('/c.gif'), format: 'gif' }, mp4('/v.mp4')]);
  await addFiles(user, ['/a.png', '/b.png', '/c.gif', '/v.mp4']);
  await user.click(screen.getByRole('tab', { name: /^Video/ }));
  await user.click(screen.getByRole('button', { name: 'WEBM' }));
  await user.click(screen.getByRole('tab', { name: /^Images/ }));
  const bulk = screen.getByRole('group', { name: 'Images: convert all to' });
  await user.click(within(bulk).getByRole('button', { name: 'JPG' }));
  expect(mocks.convert.mock.calls.map((call) => call[1])).toEqual(['/v.mp4', '/a.png', '/b.png']);
  await user.click(screen.getByRole('tab', { name: /^Video/ }));
  expect(screen.getByText('Converting to WEBM')).toBeInTheDocument();
});

it('clears only finished items in the visible category', async () => {
  const user = await open();
  mocks.convert.mockImplementation(async (_id, path) => ({ files: [path + '.out'], dir: null }));
  await addFiles(user, ['/a.png', '/v.mp4']);
  await user.click(screen.getByRole('button', { name: 'JPG' }));
  await user.click(screen.getByRole('button', { name: 'WEBM' }));
  await user.click(screen.getByRole('tab', { name: /^Video/ }));
  await user.click(screen.getByRole('button', { name: 'Clear finished' }));
  await user.click(screen.getByRole('tab', { name: /^All/ }));
  expect(screen.getByText('a.png')).toBeInTheDocument();
  expect(screen.queryByText('v.mp4')).toBeNull();
});

it('loads only visible visual thumbnails on request and restores format badges', async () => {
  const user = await open();
  await addFiles(user, ['/poster.png', '/clip.mp4', '/sound.flac']);
  expect(mocks.thumbnail).not.toHaveBeenCalled();
  let show!: () => void;
  const callbacks: (() => void)[] = [];
  vi.stubGlobal('IntersectionObserver', class {
    constructor(cb: (entries: { isIntersecting: boolean }[]) => void) {
      show = () => cb([{ isIntersecting: true }]);
      callbacks.push(show);
    }
    observe() {}
    disconnect() {}
  });
  try {
    mocks.thumbnail.mockResolvedValue(new Uint8Array([255,216,255,217]).buffer);
    await user.click(screen.getByRole('button', {name:'Settings'}));
    await user.click(screen.getByRole('switch', {name:'Show thumbnails'}));
    await user.keyboard('{Escape}');
    expect(mocks.thumbnail).not.toHaveBeenCalled();
    await act(async () => callbacks.forEach(f => f()));
    await vi.waitFor(() => expect(mocks.thumbnail).toHaveBeenCalledTimes(2));
    expect(mocks.thumbnail.mock.calls.map(c => c[0])).toEqual(['/poster.png','/clip.mp4']);
    await user.click(screen.getByRole('button', {name:'Settings'}));
    await user.click(screen.getByRole('switch', {name:'Show thumbnails'}));
    await user.keyboard('{Escape}');
    expect(screen.getByText('PNG')).toBeInTheDocument();
    expect(document.querySelector('li img')).toBeNull();
  } finally { vi.unstubAllGlobals(); }
});

describe('Word, Excel and PowerPoint', () => {
  const docx = (path: string): FileInfo => ({
    ...png(path),
    format: 'docx',
    label: 'DOCX',
    kind: 'document',
    targets: [{ format: 'pdf', label: 'PDF', top: true }],
  });

  it('says what is missing from the result', async () => {
    const user = await open();
    mocks.inspect.mockResolvedValue([docx('/p/rapor.docx')]);
    mocks.convert.mockImplementation(async () => ({ files: ['/p/rapor.pdf'], dir: null, notes: ['chart', 'comments'] }));
    await addFiles(user, ['/p/rapor.docx']);
    await user.click(await screen.findByRole('button', { name: 'PDF' }));
    expect(await screen.findByText('Different or missing: charts, comments')).toBeInTheDocument();
  });

  it('says that speaker notes are not printed', async () => {
    const user = await open();
    mocks.inspect.mockResolvedValue([{ ...docx('/p/sunum.pptx'), format: 'pptx', label: 'PPTX' }]);
    mocks.convert.mockImplementation(async () => ({ files: ['/p/sunum.pdf'], dir: null, notes: ['speakerNotes', 'missingLetters'] }));
    await addFiles(user, ['/p/sunum.pptx']);
    await user.click(await screen.findByRole('button', { name: 'PDF' }));
    expect(await screen.findByText('Different or missing: speaker notes, unsupported letters')).toBeInTheDocument();
  });
});
