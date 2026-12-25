import { expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock('@tauri-apps/plugin-dialog', () => mocks);

import { api } from './ipc';

it('offers PDFs from scanners, whose extension is often in capitals', async () => {
  mocks.open.mockResolvedValueOnce(['/d/SCAN0001.PDF']).mockResolvedValueOnce(null);
  expect(await api.pickPdfs()).toEqual(['/d/SCAN0001.PDF']);
  // Linux'un dosya seçicisi büyük ve küçük harfi ayırır.
  expect(mocks.open.mock.calls[0][0]).toMatchObject({ multiple: true, filters: [{ extensions: ['pdf', 'PDF'] }] });
  expect(await api.pickPdfs()).toEqual([]);
});

it('names the filter of the file picker in the language of the app', async () => {
  mocks.open.mockReset().mockResolvedValueOnce(['/d/a.docx']);
  expect(await api.pickFiles('Bütün dosyalar')).toEqual(['/d/a.docx']);
  const [options] = mocks.open.mock.calls[0];
  expect(options).toEqual({ multiple: true, directory: false, filters: [{ name: 'Bütün dosyalar', extensions: ['*'] }] });
});
