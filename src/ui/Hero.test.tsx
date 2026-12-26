import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import css from '../index.css?raw';
import { Hero } from './Hero';
import type { Hue } from './kinds';

const KINDS = ['image', 'video', 'audio', 'subtitle', 'pdf', 'document', 'gif'] as const;

const tones = (kind: Hue) => {
  const { container } = render(<Hero look="folder" kind={kind} />);
  return [...container.querySelectorAll<SVGGElement>('.pf-toned')].map((g) => g.style.getPropertyValue('--tone'));
};

describe('Hero folder', () => {
  it('keeps the sheets apart when all of them have the colour of one kind', () => {
    for (const kind of KINDS) {
      const t = tones(kind);
      expect(t).toHaveLength(5);
      // Yan yana duran iki kâğıt aynı tonda olursa tek parça görünür.
      t.forEach((tone, i) => expect(tone, kind).not.toBe(t[i + 1]));
    }
  });

  it('is the same purple folder on every tab; only the sheets take the colour of the kind', () => {
    for (const kind of ['all', ...KINDS] as const) {
      const { container } = render(<Hero look="folder" kind={kind} />);
      expect(container.querySelector('svg > path')?.getAttribute('class'), kind).toContain('fill-(--all)');
    }
    expect(css).toMatch(/\.pf-hero \.pf-front \{[^}]*fill: var\(--all\);/);
    const sheets = KINDS.map((kind) => css.match(new RegExp(`\\.pf-toned\\.pf-k-${kind} \\{ --sheet: (#[0-9A-F]{6}); \\}`))?.[1]);
    expect(sheets).not.toContain(undefined);
    expect(new Set(sheets).size).toBe(KINDS.length);
  });

  it('gives every sheet its own colour on the "all" tab', () => {
    expect(tones('all')).toEqual([]);
  });
});
