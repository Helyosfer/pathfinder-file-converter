import { describe, expect, it } from 'vitest';
import { dropAt, layoutOf, position, ratioOf, scrollFor, visible } from './layout';

const A4 = ratioOf([[595, 842]]);

describe('the page grid', () => {
  it('fills the row at every width without overflowing it', () => {
    for (let width = 200; width <= 1100; width += 7) {
      for (const height of [200, 600]) {
        const l = layoutOf(width, height, 500, A4);
        const last = position(l, l.cols - 1);
        expect(l.left).toBeGreaterThanOrEqual(0);
        expect(last.x + l.w).toBeLessThanOrEqual(width);
        // Artan yer bir sütundan azdır ve iki yana eşittir.
        expect(Math.abs(width - last.x - l.w - l.left)).toBeLessThanOrEqual(1);
        expect(l.left).toBeLessThan(10 + l.cols);
      }
    }
  });

  it('has lower rows when every page is wide, and never higher than an upright A4', () => {
    const slides = layoutOf(800, 600, 9, ratioOf([[960, 540], [960, 540]]));
    const mixed = layoutOf(800, 600, 9, ratioOf([[960, 540], [595, 842]]));
    expect(slides.h).toBeLessThan(mixed.h * 0.7);
    expect(ratioOf([[200, 4000]])).toBe(A4);
    expect(ratioOf([])).toBe(A4);
    expect(ratioOf([[5000, 10]])).toBeGreaterThan(0.5);
  });

  it('draws only the rows in view, plus one on each side', () => {
    const l = layoutOf(800, 600, 1000, A4);
    const [first, last] = visible(l, 1000, 5000, 600);
    expect(last - first).toBeLessThanOrEqual(6 * l.cols);
    expect(position(l, first).y + l.h).toBeLessThan(5000);
    expect(position(l, last).y).toBeGreaterThan(5600);
    expect(visible(l, 1000, 0, 600)[0]).toBe(0);
    expect(visible(l, 1000, l.height, 600)[1]).toBe(1000);
    expect(visible(l, 0, 0, 600)).toEqual([0, 0]);
  });

  it('drops a page before or after the one under the pointer', () => {
    const l = layoutOf(800, 600, 20, A4);
    for (const i of [0, 3, l.cols - 1, l.cols, 19]) {
      const { x, y } = position(l, i);
      expect(dropAt(l, 20, x + 5, y + 40).to).toBe(i);
      expect(dropAt(l, 20, x + l.w - 5, y + 40).to).toBe(i + 1);
    }
    // Son sayfanın sağındaki ve altındaki boşluk da sondur; üst boşluk baştır.
    expect(dropAt(l, 20, 790, l.height + 400).to).toBe(20);
    expect(dropAt(l, 20, -50, -50).to).toBe(0);
    expect(dropAt(l, 0, 50, 50).to).toBe(0);
  });

  it('shows the marker on the row of the pointer', () => {
    const l = layoutOf(800, 600, 20, A4);
    const end = dropAt(l, 20, 795, position(l, 0).y + 10);
    const start = dropAt(l, 20, 5, position(l, l.cols).y + 10);
    expect(end.to).toBe(start.to);
    expect(end.y).toBe(position(l, 0).y);
    expect(start.y).toBe(position(l, l.cols).y);
  });

  it('scrolls just enough to show a page', () => {
    const l = layoutOf(800, 600, 100, A4);
    expect(scrollFor(l, 0, 0, 600)).toBe(0);
    const far = scrollFor(l, 60, 0, 600);
    const { y } = position(l, 60);
    expect([y >= far, y + l.h <= far + 600]).toEqual([true, true]);
    expect(scrollFor(l, 60, far, 600)).toBe(far);
    expect(scrollFor(l, 0, far, 600)).toBe(0);
  });
});
