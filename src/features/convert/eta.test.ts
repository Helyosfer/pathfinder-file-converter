import { describe, expect, it } from 'vitest';
import {
  addSample,
  averageRemaining,
  formatClock,
  isStalled,
  remaining,
  roundRemaining,
  settle,
  WINDOW_MS,
  type Sample,
} from './eta';

/** `secs` saniye boyunca her `every` ms'de bir düzgün ilerleme (`rate`: saniyede oran). */
function steady(rate: number, secs: number, every = 500, p0 = 0.05, t0 = 0): Sample[] {
  let s: Sample[] = [];
  for (let t = 0; t <= secs * 1000; t += every) s = addSample(s, { t: t0 + t, p: Math.min(1, p0 + (rate * t) / 1000) });
  return s;
}

describe('addSample', () => {
  it('keeps only forward progress', () => {
    let s = addSample([], { t: 0, p: 0.1 });
    s = addSample(s, { t: 500, p: 0.1 });
    s = addSample(s, { t: 900, p: 0.05 });
    s = addSample(s, { t: 1000, p: 0.2 });
    expect(s).toEqual([
      { t: 0, p: 0.1 },
      { t: 1000, p: 0.2 },
    ]);
  });

  it('drops old samples but keeps one reference before the window', () => {
    const s = steady(0.01, 60);
    expect(s[0].t).toBeLessThanOrEqual(s.at(-1)!.t - WINDOW_MS);
    expect(s[1].t).toBeGreaterThan(s.at(-1)!.t - WINDOW_MS);
  });
});

describe('remaining', () => {
  it('is unknown in the first seconds and with too little progress', () => {
    expect(remaining([], 0)).toBeNull();
    expect(remaining(steady(0.02, 2), 2000)).toBeNull();
    // 3 sn'de %0,3: ilerleme çok az, tahmin saçma olurdu.
    expect(remaining(steady(0.001, 10), 10_000)).toBeNull();
  });

  it('estimates steady work correctly', () => {
    // Saniyede %2, 10 sn'de 0,25'e gelindi: kalan 0,75 / 0,02 = 37,5 sn.
    expect(remaining(steady(0.02, 10), 10_000)).toBeCloseTo(37.5, 0);
  });

  it('counts down between progress events', () => {
    const s = steady(0.02, 10);
    expect(remaining(s, 10_400)).toBeCloseTo(37.1, 0);
  });

  it('follows a slower second phase within the window', () => {
    let s = steady(0.05, 9, 500, 0.05); // hızlı: 0,05 → 0,5
    const t0 = s.at(-1)!.t;
    for (let t = 500; t <= 30_000; t += 500) s = addSample(s, { t: t0 + t, p: 0.5 + (0.01 * t) / 1000 });
    // Şimdi saniyede %1: kalan (1 − 0,8) / 0,01 = 20 sn.
    expect(remaining(s, t0 + 30_000)).toBeCloseTo(20, 0);
  });

  it('ignores the first jump of a job that starts late (GIF after its palette pass)', () => {
    const s = steady(0.02, 10, 500, 0.3, 8_000);
    expect(remaining(s, 18_000)).toBeCloseTo(25, 0);
  });
});

describe('isStalled', () => {
  it('notices when progress stops for a while', () => {
    const s = steady(0.02, 10);
    expect(isStalled(s, 10_600)).toBe(false);
    expect(isStalled(s, 17_000)).toBe(true);
  });

  it('allows long gaps when events are naturally sparse', () => {
    // %1 = 6 sn süren uzun iş: olaylar 6 sn arayla gelir, donma sayılmaz.
    const s = steady(1 / 600, 120, 6000);
    expect(isStalled(s, 120_000 + 7000)).toBe(false);
    expect(isStalled(s, 120_000 + 30_000)).toBe(true);
  });

  it('a job without progress is not "stalled"; it is simply unknown', () => {
    expect(isStalled([], 50_000)).toBe(false);
  });
});

describe('settle', () => {
  it('starts from the first estimate and counts down on its own', () => {
    const a = settle(null, 40, 1000)!;
    expect(a).toEqual({ value: 40, at: 1000 });
    // 3 sn sonra tahmin hâlâ 37 civarı: çapa değişmez, gösterilen 37.
    expect(settle(a, 37.6, 4000)).toBe(a);
  });

  it('does not jump on small noise but follows real changes', () => {
    const a = settle(null, 40, 0)!;
    expect(settle(a, 43, 0)).toBe(a);
    expect(settle(a, 60, 0)).toEqual({ value: 60, at: 0 });
  });

  it('forgets the anchor when the estimate is unknown', () => {
    expect(settle({ value: 10, at: 0 }, null, 1)).toBeNull();
  });

  it('a noisy but steady job shows a smooth countdown', () => {
    // Hızı ±%40 dalgalanan iş: gösterilen değer hiçbir saniyede 5 sn'den çok yukarı zıplamaz.
    let s: Sample[] = [];
    let p = 0.05;
    let anchor = null;
    let shown: number[] = [];
    for (let t = 0; t <= 50_000; t += 500) {
      const speed = 0.018 * (1 + 0.4 * Math.sin(t / 3000));
      p = Math.min(0.95, p + speed / 2);
      s = addSample(s, { t, p });
      if (t % 1000 === 0) {
        anchor = settle(anchor, remaining(s, t), t);
        if (anchor) shown.push(anchor.value - (t - anchor.at) / 1000);
      }
    }
    shown = shown.slice(2);
    expect(shown.length).toBeGreaterThan(30);
    const ups = shown.slice(1).map((v, i) => v - shown[i]).filter((d) => d > 0);
    expect(Math.max(0, ...ups)).toBeLessThan(5);
  });
});

describe('averageRemaining', () => {
  it('uses the average rate since the start, with guards', () => {
    expect(averageRemaining(0.01, 10_000)).toBeNull();
    expect(averageRemaining(0.5, 2_000)).toBeNull();
    expect(averageRemaining(0.25, 30_000)).toBeCloseTo(90, 5);
  });
});

describe('roundRemaining', () => {
  it('rounds to friendly steps', () => {
    expect(roundRemaining(3)).toEqual({ key: 'fewSeconds' });
    expect(roundRemaining(12)).toEqual({ key: 'seconds', count: 15 });
    expect(roundRemaining(41)).toEqual({ key: 'seconds', count: 45 });
    expect(roundRemaining(57)).toEqual({ key: 'minutes', count: 1 });
    expect(roundRemaining(100)).toEqual({ key: 'minutes', count: 2 });
    expect(roundRemaining(44 * 60)).toEqual({ key: 'minutes', count: 44 });
    expect(roundRemaining(83 * 60)).toEqual({ key: 'hours', hours: 1, minutes: 25 });
  });
});

describe('formatClock', () => {
  it('shows elapsed time like a stopwatch', () => {
    expect(formatClock(0)).toBe('0:00');
    expect(formatClock(7_400)).toBe('0:07');
    expect(formatClock(65_000)).toBe('1:05');
    expect(formatClock(3_723_000)).toBe('1:02:03');
  });
});
