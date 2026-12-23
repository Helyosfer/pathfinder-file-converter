import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from './ipc.demo';
import { OPENH264_NOTICE } from './ipc';

describe('demo OpenH264 component (simulated, no network)', () => {
  afterEach(() => vi.useRealTimers());

  it('starts not installed and cannot be enabled before download', async () => {
    const s = await api.openh264Status();
    expect(s).toMatchObject({ state: 'notInstalled', enabled: false, version: null, availableVersion: '2.7.0' });
    await expect(api.openh264SetEnabled(true)).rejects.toBe('notInstalled');
  });

  it('download can be cancelled, then completes and enables; remove disables', async () => {
    vi.useFakeTimers();
    const seen: number[] = [];
    const first = api.openh264Download((p) => {
      seen.push(p);
      if (seen.length === 3) void api.openh264Cancel();
    });
    const rejected = expect(first).rejects.toBe('cancelled');
    await vi.runAllTimersAsync();
    await rejected;
    expect((await api.openh264Status()).state).toBe('notInstalled');

    const done = api.openh264Download(() => {});
    await vi.runAllTimersAsync();
    expect(await done).toMatchObject({ state: 'installed', enabled: true, version: '2.7.0', lastError: null });

    expect(await api.openh264SetEnabled(false)).toMatchObject({ enabled: false });
    expect(await api.openh264Remove()).toMatchObject({ state: 'notInstalled', enabled: false, version: null });
  });

  it('shows the full Cisco license text', async () => {
    const text = await api.openh264License();
    expect(text).toContain(OPENH264_NOTICE);
    expect(text).toContain('THIS PRODUCT IS LICENSED UNDER THE AVC PATENT PORTFOLIO LICENSE');
  });
});
