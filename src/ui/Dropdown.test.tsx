import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Dropdown } from './Dropdown';

function Menu() {
  return (
    <Dropdown
      label="Formats"
      trigger={(p) => (
        <button ref={p.ref} type="button" onClick={p.toggle} aria-expanded={p.open}>
          More
        </button>
      )}
    >
      {(close) => (
        <button type="button" role="menuitem" onClick={close}>
          MOV
        </button>
      )}
    </Dropdown>
  );
}

describe('Dropdown', () => {
  it('stays open when the page scrolls under it (rows growing while jobs run)', async () => {
    render(<Menu />);
    fireEvent.click(screen.getByRole('button', { name: 'More' }));
    act(() => {
      window.dispatchEvent(new Event('scroll'));
      document.body.dispatchEvent(new Event('scroll', { bubbles: false }));
    });
    await act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));
    expect(screen.getByRole('menuitem', { name: 'MOV' })).toBeInTheDocument();
  });

  it('closes on outside click and on Escape', () => {
    render(<Menu />);
    fireEvent.click(screen.getByRole('button', { name: 'More' }));
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('menuitem')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'More' }));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('menuitem')).toBeNull();
  });
});
