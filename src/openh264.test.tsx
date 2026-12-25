// İsteğe bağlı OpenH264 bileşeninin arayüzü: Ayarlar'daki bölüm, indirme onayı, lisans, kaldırma ve
// dönüşümde `needsH264` penceresi. Gerçek IPC yerine sahte `api` kullanılır.
import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import i18n from './i18n';
import en from './i18n/en.json';
import tr from './i18n/tr.json';
import type { FileInfo, JobResult, Openh264Error, Openh264Status, Settings } from './lib/ipc';
import { OPENH264_ERRORS } from './features/components/openh264';

const NOTICE = 'OpenH264 Video Codec provided by Cisco Systems, Inc.';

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

const webm = (path: string): FileInfo => ({
  path,
  name: path.split('/').pop()!,
  size: 18_900_000,
  format: 'webm',
  label: 'WEBM',
  kind: 'video',
  extMismatch: false,
  targets: [
    { format: 'mp4', label: 'MP4', top: true },
    { format: 'mp3', label: 'MP3', top: true },
    { format: 'gif', label: 'GIF', top: true },
  ],
  error: null,
});

const configured = (over: Partial<Settings> = {}): Settings => ({
  version: 1,
  language: 'en',
  outputDir: null,
  perf: { level: 'high', configured: true, jobs: 4, compressSeconds: 30 },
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

const status = (over: Partial<Openh264Status> = {}): Openh264Status => ({
  state: 'notInstalled',
  enabled: false,
  version: null,
  availableVersion: '2.7.0',
  lastError: null,
  ...over,
});
const installed = (enabled = true) => status({ state: 'installed', enabled, version: '2.7.0' });

beforeEach(() => {
  vi.resetAllMocks();
  mocks.onDrop.mockResolvedValue(() => {});
  mocks.inspect.mockImplementation(async (paths: string[]) => paths.map(webm));
  mocks.gpuStatus.mockResolvedValue({ available: false });
  mocks.appVersion.mockResolvedValue('0.1.0');
  mocks.getSettings.mockResolvedValue(configured());
  mocks.saveSettings.mockImplementation(async (s: Settings) => s);
  mocks.cancel.mockResolvedValue(undefined);
  mocks.openh264Status.mockResolvedValue(status());
  mocks.openh264Cancel.mockResolvedValue(undefined);
  mocks.openh264License.mockResolvedValue(`OpenH264 binary license\n\n${NOTICE}\n\nAVC PATENT PORTFOLIO LICENSE`);
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

async function open(settings?: Settings) {
  if (settings) mocks.getSettings.mockResolvedValue(settings);
  const user = userEvent.setup();
  render(<App />);
  await act(async () => {});
  return user;
}

/** Ayarları açar ve "İsteğe bağlı bileşenler" bölümünü döner. */
async function openSettings(user: ReturnType<typeof userEvent.setup>, name = 'Settings') {
  await user.click(screen.getByRole('button', { name }));
  await act(async () => {});
  return screen.getByRole('region', { name: name === 'Settings' ? 'Optional components' : 'İsteğe bağlı bileşenler' });
}

/** "Cisco'dan indir" → onay penceresinde "İndir". İndirmenin ilerleme işlevini döner. */
async function confirmDownload(user: ReturnType<typeof userEvent.setup>, from: HTMLElement, button = 'Download from Cisco') {
  let progress!: (p: number) => void;
  let finish!: (s: Openh264Status) => void;
  let fail!: (e: Openh264Error) => void;
  mocks.openh264Download.mockImplementation(
    (onProgress: (p: number) => void) =>
      new Promise<Openh264Status>((resolve, reject) => {
        progress = onProgress;
        finish = resolve;
        fail = reject;
      }),
  );
  await user.click(within(from).getByRole('button', { name: button }));
  const dlg = screen.getByRole('dialog', { name: 'Download the OpenH264 component' });
  expect(mocks.openh264Download).not.toHaveBeenCalled();
  await user.click(within(dlg).getByRole('button', { name: 'Download' }));
  expect(mocks.openh264Download).toHaveBeenCalledTimes(1);
  return {
    progress: (p: number) => act(() => progress(p)),
    finish: (s: Openh264Status) => act(async () => finish(s)),
    fail: (e: Openh264Error) => act(async () => fail(e)),
  };
}

describe('Settings → Optional components → H.264 video support', () => {
  it('is hidden on Windows, where the system encoder is used', async () => {
    const agent = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Windows NT 10.0; Win64; x64)');
    try {
      const user = await open();
      await user.click(screen.getByRole('button', { name: 'Settings' }));
      expect(await screen.findByRole('button', { name: 'Third-party licenses' })).toBeInTheDocument();
      expect(screen.queryByRole('region', { name: 'Optional components' })).toBeNull();
      expect(screen.queryByRole('button', { name: 'OpenH264 (Cisco) license' })).toBeNull();
      expect(document.body.textContent).toContain('Automatic uses the GPU');
      expect(document.body.textContent).not.toContain('H.264 component');
    } finally {
      agent.mockRestore();
    }
  });

  it('is not installed by default and never downloads on start or when opening settings', async () => {
    const user = await open();
    expect(mocks.openh264Status).not.toHaveBeenCalled();
    const section = await openSettings(user);
    expect(mocks.openh264Status).toHaveBeenCalled();
    expect(within(section).getByText('H.264 video support')).toBeInTheDocument();
    expect(within(section).getByText('Not installed')).toBeInTheDocument();
    expect(
      within(section).getByText(
        "Some videos need Cisco's free OpenH264 component to be converted to MP4. Your files stay on your computer.",
      ),
    ).toBeInTheDocument();
    expect(within(section).getByRole('button', { name: 'License information' })).toBeInTheDocument();
    // Kurulu değilken anahtar ve zorunlu metin yok; ana ekranda da hiçbir uyarı yok.
    expect(within(section).queryByRole('switch')).toBeNull();
    expect(mocks.openh264Download).not.toHaveBeenCalled();
  });

  it('does not download unless the confirmation is accepted', async () => {
    const user = await open();
    const section = await openSettings(user);
    await user.click(within(section).getByRole('button', { name: 'Download from Cisco' }));
    const dlg = screen.getByRole('dialog', { name: 'Download the OpenH264 component' });
    expect(within(dlg).getByText(/directly from Cisco's official server \(ciscobinary\.openh264\.org\)/)).toBeInTheDocument();
    expect(within(dlg).getByText(/not sent anywhere/)).toBeInTheDocument();
    expect(within(dlg).getByText(/IP address/)).toBeInTheDocument();
    expect(within(dlg).getByText(/about 0\.6 MB/)).toBeInTheDocument();
    expect(within(dlg).getByText(/No internet connection is needed afterwards/)).toBeInTheDocument();
    // Odak güvenli düğmede: Enter indirmeyi başlatmaz.
    expect(within(dlg).getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await user.click(within(dlg).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Download the OpenH264 component' })).toBeNull();

    await user.click(within(section).getByRole('button', { name: 'Download from Cisco' }));
    await user.keyboard('{Enter}');
    await user.click(within(section).getByRole('button', { name: 'Download from Cisco' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: 'Download the OpenH264 component' })).toBeNull();
    // Escape yalnızca onay penceresini kapattı, ayarlar açık.
    expect(screen.getByRole('dialog', { name: 'Settings' })).toBeInTheDocument();
    expect(mocks.openh264Download).not.toHaveBeenCalled();
  });

  it('downloads after confirmation, shows progress and can cancel', async () => {
    const user = await open();
    const section = await openSettings(user);
    const dl = await confirmDownload(user, section);
    dl.progress(0.42);
    const bar = within(section).getByRole('progressbar', { name: 'Downloading the H.264 component' });
    expect(bar).toHaveAttribute('aria-valuenow', '42');
    expect(within(section).getByText('Downloading 42%')).toBeInTheDocument();
    expect(within(section).getByRole('button', { name: 'Cancel download' })).toHaveFocus();
    await user.click(within(section).getByRole('button', { name: 'Cancel download' }));
    expect(mocks.openh264Cancel).toHaveBeenCalledTimes(1);
    await dl.fail('cancelled');
    expect(within(section).getByText('Download cancelled.')).toBeInTheDocument();
    expect(within(section).queryByRole('progressbar')).toBeNull();
  });

  it('turns on after a successful download and shows the version', async () => {
    const user = await open();
    const section = await openSettings(user);
    const dl = await confirmDownload(user, section);
    await dl.finish(installed());
    expect(within(section).getByText('On')).toBeInTheDocument();
    expect(within(section).getByText(/2\.7\.0/)).toBeInTheDocument();
    expect(within(section).getByRole('switch', { name: 'Use H.264 video support' })).toHaveAttribute('aria-checked', 'true');
  });

  it.each(OPENH264_ERRORS.filter((c) => c !== 'cancelled'))('explains the %s error and offers a retry', async (code) => {
    const user = await open();
    const section = await openSettings(user);
    const dl = await confirmDownload(user, section);
    await dl.fail(code);
    const alert = within(section).getByRole('alert');
    expect(alert).toHaveTextContent(en.openh264.errors[code]);
    expect(alert.textContent).not.toContain(code);
    // Yeniden deneme de onaydan geçer.
    await user.click(within(section).getByRole('button', { name: 'Try again' }));
    expect(screen.getByRole('dialog', { name: 'Download the OpenH264 component' })).toBeInTheDocument();
    expect(mocks.openh264Download).toHaveBeenCalledTimes(1);
  });

  it('has a translated message for every component error in both languages', () => {
    for (const code of OPENH264_ERRORS) {
      expect(en.openh264.errors[code], code).toBeTruthy();
      expect(tr.openh264.errors[code], code).toBeTruthy();
    }
  });

  it('offers to download a damaged component again, never on its own', async () => {
    mocks.openh264Status.mockResolvedValue(status({ state: 'broken', enabled: true, version: '2.7.0' }));
    const user = await open();
    const section = await openSettings(user);
    expect(within(section).getByText('Damaged — download again')).toBeInTheDocument();
    expect(mocks.openh264Download).not.toHaveBeenCalled();
    await user.click(within(section).getByRole('button', { name: 'Download again' }));
    expect(screen.getByRole('dialog', { name: 'Download the OpenH264 component' })).toBeInTheDocument();
    expect(mocks.openh264Download).not.toHaveBeenCalled();
  });

  it('says when the component is not available on this system', async () => {
    mocks.openh264Status.mockResolvedValue(status({ state: 'unsupported' }));
    const user = await open();
    const section = await openSettings(user);
    expect(within(section).getByText('Not available on this system')).toBeInTheDocument();
    expect(within(section).queryByRole('button', { name: 'Download from Cisco' })).toBeNull();
  });

  it('switches an installed component on and off with the Cisco notice next to it', async () => {
    mocks.openh264Status.mockResolvedValue(installed(true));
    mocks.openh264SetEnabled.mockImplementation(async (on: boolean) => installed(on));
    const user = await open();
    const section = await openSettings(user);
    expect(within(section).getByText(NOTICE)).toBeInTheDocument();
    expect(within(section).getByText('Version 2.7.0')).toBeInTheDocument();
    const sw = within(section).getByRole('switch', { name: 'Use H.264 video support' });
    expect(sw).toHaveAttribute('aria-checked', 'true');
    await user.click(sw);
    expect(mocks.openh264SetEnabled).toHaveBeenLastCalledWith(false);
    expect(sw).toHaveAttribute('aria-checked', 'false');
    expect(within(section).getByText('Off')).toBeInTheDocument();
    await user.click(sw);
    expect(mocks.openh264SetEnabled).toHaveBeenLastCalledWith(true);
    expect(sw).toHaveAttribute('aria-checked', 'true');
  });

  it('shows the Cisco notice untranslated in Turkish', async () => {
    mocks.openh264Status.mockResolvedValue(installed(false));
    const user = await open(configured({ language: 'tr' }));
    const section = await openSettings(user, 'Ayarlar');
    expect(within(section).getByText('H.264 video desteği')).toBeInTheDocument();
    expect(within(section).getByText('Kapalı')).toBeInTheDocument();
    expect(within(section).getByText(NOTICE)).toBeInTheDocument();
    expect(within(section).getByRole('switch', { name: 'H.264 video desteğini kullan' })).toHaveAttribute('aria-checked', 'false');
  });

  it('shows the full license text from the app in a dialog', async () => {
    const user = await open();
    const section = await openSettings(user);
    const opener = within(section).getByRole('button', { name: 'License information' });
    await user.click(opener);
    const dlg = await screen.findByRole('dialog', { name: 'OpenH264 license (Cisco)' });
    expect(await within(dlg).findByText(/AVC PATENT PORTFOLIO LICENSE/)).toBeInTheDocument();
    expect(within(dlg).getByText(/OpenH264 Video Codec provided by Cisco Systems, Inc\./)).toBeInTheDocument();
    await user.click(within(dlg).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog', { name: 'OpenH264 license (Cisco)' })).toBeNull();
    expect(opener).toHaveFocus();
  });

  it('removes the component only after confirmation and explains failures', async () => {
    mocks.openh264Status.mockResolvedValue(installed(true));
    mocks.openh264Remove.mockRejectedValueOnce('inUse').mockResolvedValue(status());
    const user = await open();
    const section = await openSettings(user);
    await user.click(within(section).getByRole('button', { name: 'Remove component' }));
    let dlg = screen.getByRole('dialog', { name: 'Remove the H.264 component?' });
    expect(within(dlg).getByText(/Only the downloaded component is removed/)).toBeInTheDocument();
    await user.click(within(dlg).getByRole('button', { name: 'Cancel' }));
    expect(mocks.openh264Remove).not.toHaveBeenCalled();

    await user.click(within(section).getByRole('button', { name: 'Remove component' }));
    dlg = screen.getByRole('dialog', { name: 'Remove the H.264 component?' });
    await user.click(within(dlg).getByRole('button', { name: 'Remove' }));
    expect(mocks.openh264Remove).toHaveBeenCalledTimes(1);
    expect(within(dlg).getByRole('alert')).toHaveTextContent(en.openh264.errors.inUse);

    await user.click(within(dlg).getByRole('button', { name: 'Remove' }));
    expect(screen.queryByRole('dialog', { name: 'Remove the H.264 component?' })).toBeNull();
    expect(within(section).getByText('Not installed')).toBeInTheDocument();
    expect(within(section).queryByText(NOTICE)).toBeNull();
  });

  it('makes the Cisco license reachable from About', async () => {
    const user = await open();
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    const panel = screen.getByRole('dialog', { name: 'Settings' });
    await user.click(within(panel).getByRole('button', { name: 'OpenH264 (Cisco) license' }));
    const dlg = await screen.findByRole('dialog', { name: 'OpenH264 license (Cisco)' });
    expect(await within(dlg).findByText(/AVC PATENT PORTFOLIO LICENSE/)).toBeInTheDocument();
    expect(mocks.openh264License).toHaveBeenCalled();
  });
});

describe('needsH264 during conversion', () => {
  /** Dosyaları ekler ve hepsini MP4'e dönüştürmeye başlar. */
  async function convertAll(user: ReturnType<typeof userEvent.setup>, paths: string[]) {
    mocks.pickFiles.mockResolvedValue(paths);
    await user.click(screen.getAllByRole('button', { name: 'Choose files' })[0]);
    await screen.findByText(paths[0].split('/').pop()!);
    // Tek dosyada toplu şerit yok: satırdaki düğme.
    const bar = paths.length > 1 ? within(screen.getByRole('group', { name: 'Video: convert all to' })) : screen;
    await user.click(bar.getByRole('button', { name: 'MP4' }));
  }

  /** Her `convert` çağrısını elde tutar; sonuç testte verilir. */
  function holdJobs() {
    const jobs: { path: string; target: string; ok: (r: JobResult) => void; fail: (e: string) => void }[] = [];
    mocks.convert.mockImplementation(
      (_id: string, path: string, target: string) =>
        new Promise<JobResult>((ok, fail) => jobs.push({ path, target, ok, fail })),
    );
    return jobs;
  }

  const NEEDS = 'Additional video support needed';

  it('asks once per batch, keeps the row errors for other formats and asks again only on a new conversion', async () => {
    const jobs = holdJobs();
    const user = await open();
    await convertAll(user, ['/v/a.webm', '/v/b.webm', '/v/c.webm']);
    expect(jobs).toHaveLength(3);
    await act(async () => jobs[0].fail('needsH264'));
    await act(async () => jobs[1].fail('needsH264'));
    await act(async () => jobs[2].fail('needsH264'));
    const dlgs = await screen.findAllByRole('dialog', { name: NEEDS });
    expect(dlgs).toHaveLength(1);
    expect(
      within(dlgs[0]).getByText(
        "This conversion needs additional video support. Download Cisco's OpenH264 component to continue converting to MP4, MOV and MKV.",
      ),
    ).toBeInTheDocument();
    expect(mocks.openh264Download).not.toHaveBeenCalled();

    await user.click(within(dlgs[0]).getByRole('button', { name: 'Other formats' }));
    expect(screen.queryByRole('dialog', { name: NEEDS })).toBeNull();
    expect(screen.getAllByText(en.errors.needsH264)).toHaveLength(3);
    await act(async () => {});
    expect(screen.queryByRole('dialog', { name: NEEDS })).toBeNull();

    // Kişi başka biçim seçebilir: "Baştan başla" hedefleri geri getirir.
    await user.click(screen.getAllByRole('button', { name: 'Start over' })[0]);
    expect(screen.getAllByRole('button', { name: 'GIF' }).length).toBeGreaterThan(0);

    // Yeni bir dönüşüm yine needsH264 verirse pencere yeniden gelir.
    await user.click(screen.getAllByRole('button', { name: 'Try again' })[0]);
    await act(async () => jobs[3].fail('needsH264'));
    expect(await screen.findAllByRole('dialog', { name: NEEDS })).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: NEEDS })).toBeNull();
    expect(mocks.openh264Download).not.toHaveBeenCalled();
    expect(mocks.openh264SetEnabled).not.toHaveBeenCalled();
  });

  it('downloads through the confirmation and re-queues only the failed rows', async () => {
    const jobs = holdJobs();
    const user = await open();
    await convertAll(user, ['/v/a.webm', '/v/b.webm', '/v/c.webm']);
    // Kişi c'yi iptal eder; a ve b bileşen ister.
    await user.click(screen.getByRole('button', { name: 'Cancel c.webm' }));
    await act(async () => jobs[0].fail('needsH264'));
    await act(async () => jobs[1].fail('needsH264'));
    const dlg = await screen.findByRole('dialog', { name: NEEDS });

    let finish!: (s: Openh264Status) => void;
    let progress!: (p: number) => void;
    mocks.openh264Download.mockImplementation(
      (onProgress: (p: number) => void) =>
        new Promise<Openh264Status>((r) => {
          progress = onProgress;
          finish = r;
        }),
    );
    await user.click(within(dlg).getByRole('button', { name: 'Download' }));
    const confirm = screen.getByRole('dialog', { name: 'Download the OpenH264 component' });
    expect(mocks.openh264Download).not.toHaveBeenCalled();
    await user.click(within(confirm).getByRole('button', { name: 'Download' }));
    expect(mocks.openh264Download).toHaveBeenCalledTimes(1);
    act(() => progress(0.5));
    expect(screen.getByRole('progressbar', { name: 'Downloading the H.264 component' })).toHaveAttribute('aria-valuenow', '50');

    await act(async () => finish(installed()));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(jobs.map((j) => [j.path, j.target])).toEqual([
      ['/v/a.webm', 'mp4'],
      ['/v/b.webm', 'mp4'],
      ['/v/c.webm', 'mp4'],
      ['/v/a.webm', 'mp4'],
      ['/v/b.webm', 'mp4'],
    ]);
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
    await act(async () => jobs[3].ok({ files: ['/v/a.mp4'], dir: null }));
    expect(screen.getByText('Saved as a.mp4')).toBeInTheDocument();
  });

  it('re-queues rows that were still running when the component got installed', async () => {
    const jobs = holdJobs();
    const user = await open();
    await convertAll(user, ['/v/a.webm', '/v/b.webm']);
    await act(async () => jobs[0].fail('needsH264'));
    const dlg = await screen.findByRole('dialog', { name: NEEDS });
    mocks.openh264Download.mockResolvedValue(installed());
    await user.click(within(dlg).getByRole('button', { name: 'Download' }));
    await user.click(within(screen.getByRole('dialog', { name: 'Download the OpenH264 component' })).getByRole('button', { name: 'Download' }));
    await act(async () => {});
    expect(jobs.map((j) => j.path)).toEqual(['/v/a.webm', '/v/b.webm', '/v/a.webm']);
    // b, kurulumdan önce başlamıştı; şimdi bileşen ister: pencere yerine kendiliğinden yeniden denenir.
    await act(async () => jobs[1].fail('needsH264'));
    expect(screen.queryByRole('dialog', { name: NEEDS })).toBeNull();
    expect(jobs.map((j) => j.path)).toEqual(['/v/a.webm', '/v/b.webm', '/v/a.webm', '/v/b.webm']);
  });

  it('offers to turn a switched-off component on, only on click', async () => {
    mocks.openh264Status.mockResolvedValue(installed(false));
    mocks.openh264SetEnabled.mockResolvedValue(installed(true));
    const jobs = holdJobs();
    const user = await open(configured({ language: 'tr' }));
    mocks.pickFiles.mockResolvedValue(['/v/a.webm']);
    await user.click(screen.getAllByRole('button', { name: 'Dosya seç' })[0]);
    await screen.findByText('a.webm');
    await user.click(screen.getByRole('button', { name: 'MP4' }));
    await act(async () => jobs[0].fail('needsH264'));
    const dlg = await screen.findByRole('dialog', { name: 'Ek video desteği gerekiyor' });
    expect(within(dlg).queryByRole('button', { name: 'İndir' })).toBeNull();
    expect(within(dlg).getByRole('button', { name: 'Vazgeç' })).toBeInTheDocument();
    expect(within(dlg).getByRole('button', { name: 'Diğer biçimler' })).toBeInTheDocument();
    expect(mocks.openh264SetEnabled).not.toHaveBeenCalled();
    await user.click(within(dlg).getByRole('button', { name: 'Aç' }));
    expect(mocks.openh264SetEnabled).toHaveBeenCalledWith(true);
    expect(mocks.openh264Download).not.toHaveBeenCalled();
    await act(async () => {});
    expect(screen.queryByRole('dialog', { name: 'Ek video desteği gerekiyor' })).toBeNull();
    expect(jobs.map((j) => j.path)).toEqual(['/v/a.webm', '/v/a.webm']);
  });

  it('cancelling in the dialog never enables or downloads', async () => {
    mocks.openh264Status.mockResolvedValue(installed(false));
    const jobs = holdJobs();
    const user = await open();
    await convertAll(user, ['/v/a.webm']);
    await act(async () => jobs[0].fail('needsH264'));
    const dlg = await screen.findByRole('dialog', { name: NEEDS });
    expect(within(dlg).getByRole('button', { name: 'Turn on' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: NEEDS })).toBeNull();
    expect(mocks.openh264SetEnabled).not.toHaveBeenCalled();
    expect(jobs).toHaveLength(1);
  });
});
