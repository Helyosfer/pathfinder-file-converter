import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Hero } from './Hero';
import type { Hue } from './kinds';

const tones = (kind: Hue) => {
  const { container } = render(<Hero look="folder" kind={kind} />);
  return [...container.querySelectorAll<SVGGElement>('.pf-toned')].map((g) => g.style.getPropertyValue('--tone'));
};

describe('Hero folder', () => {
  it('keeps the sheets apart when all of them have the colour of one kind', () => {
    for (const kind of ['image', 'video', 'audio', 'pdf', 'document', 'gif'] as const) {
      const t = tones(kind);
      expect(t).toHaveLength(5);
      // Yan yana duran iki kâğıt aynı tonda olursa tek parça görünür; %100 klasörün kendi rengidir.
      t.forEach((tone, i) => expect(tone, kind).not.toBe(t[i + 1]));
      expect(t).not.toContain('100%');
    }
  });

  it('gives every sheet its own colour on the "all" tab', () => {
    expect(tones('all')).toEqual([]);
  });
});
