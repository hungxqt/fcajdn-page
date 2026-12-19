import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { resetThemeStoreForTests } from '@/lib/theme/themeStore';
import {
  flushMicrotasks,
  installMatchMedia,
  installViewTransitionFakes,
  type MatchMediaFake,
} from '@/lib/theme/__tests__/viewTransitionFakes';
import { ThemeQuickToggle } from '../ThemeQuickToggle';
import { ThemeSelector } from '../ThemeSelector';

const root = document.documentElement;

function radios() {
  return ['System', 'Light', 'Ink'].map((name) => screen.getByRole('radio', { name }));
}

function expectChecked(name: 'System' | 'Light' | 'Ink') {
  for (const radio of radios()) {
    const checked = radio.textContent === name;
    expect(radio).toHaveAttribute('aria-checked', String(checked));
    expect(radio).toHaveAttribute('tabindex', checked ? '0' : '-1');
  }
}

describe('ThemeSelector', () => {
  let media: MatchMediaFake;

  beforeEach(() => {
    resetThemeStoreForTests();
    window.localStorage.clear();
    root.setAttribute('data-ink-theme', 'enabled');
    root.removeAttribute('data-theme');
    media = installMatchMedia(false);
  });

  afterEach(() => {
    cleanup();
    resetThemeStoreForTests();
    media.restore();
    root.removeAttribute('data-ink-theme');
    root.removeAttribute('data-theme');
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  it('is a "Theme" radio group of System, Light and Ink with one tab stop on the checked option', () => {
    render(<ThemeSelector />);
    const group = screen.getByRole('radiogroup', { name: 'Theme' });
    expect(group).toHaveAttribute('data-slot', 'theme-selector');
    expect(radios()).toHaveLength(3);
    expectChecked('System');
    for (const radio of radios()) {
      expect(radio.tagName).toBe('BUTTON');
      expect(radio).toHaveAttribute('type', 'button');
      expect(radio.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
      expect(radio.className).toMatch(/rounded-lg/);
      expect(radio.className).toMatch(/focus-visible:shadow-focus/);
      expect(radio.className).toMatch(/disabled:opacity-50/);
    }
  });

  it('selects with a click, stores the choice and renders the theme', async () => {
    const user = userEvent.setup();
    render(<ThemeSelector />);
    await user.click(screen.getByRole('radio', { name: 'Ink' }));
    expectChecked('Ink');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
    expect(root.getAttribute('data-theme')).toBe('ink');

    await user.click(screen.getByRole('radio', { name: 'System' }));
    expectChecked('System');
    expect(root.getAttribute('data-theme')).toBe('light');
  });

  it('moves focus and selection with the arrow keys, Home and End (wrapping)', async () => {
    const user = userEvent.setup();
    render(<ThemeSelector />);
    const [system, light, ink] = radios();

    await user.tab();
    expect(system).toHaveFocus();

    await user.keyboard('{ArrowRight}');
    expect(light).toHaveFocus();
    expectChecked('Light');

    await user.keyboard('{ArrowDown}');
    expect(ink).toHaveFocus();
    expectChecked('Ink');
    expect(root.getAttribute('data-theme')).toBe('ink');

    await user.keyboard('{ArrowRight}');
    expect(system).toHaveFocus();
    expectChecked('System');

    await user.keyboard('{ArrowLeft}');
    expect(ink).toHaveFocus();
    expectChecked('Ink');

    await user.keyboard('{Home}');
    expect(system).toHaveFocus();
    expectChecked('System');

    await user.keyboard('{End}');
    expect(ink).toHaveFocus();
    expectChecked('Ink');

    await user.keyboard('{ArrowUp}');
    expect(light).toHaveFocus();
    expectChecked('Light');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('light');
  });

  it('leaves the group with one Tab from the checked option', async () => {
    const user = userEvent.setup();
    render(
      <>
        <ThemeSelector />
        <button type="button">After</button>
      </>,
    );
    await user.click(screen.getByRole('radio', { name: 'Light' }));
    await user.tab();
    expect(screen.getByRole('button', { name: 'After' })).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveFocus();
  });

  it('checks the focused option with Space', async () => {
    const user = userEvent.setup();
    render(<ThemeSelector />);
    screen.getByRole('radio', { name: 'Ink' }).focus();
    await user.keyboard(' ');
    expectChecked('Ink');
  });

  it('names the group from a visible caption or an external label', () => {
    const { unmount } = render(<ThemeSelector label="Theme" fullWidth />);
    const group = screen.getByRole('radiogroup', { name: 'Theme' });
    expect(group).toHaveAttribute('aria-labelledby');
    expect(screen.getByText('Theme', { selector: 'span' })).toHaveAttribute('id', group.getAttribute('aria-labelledby'));
    expect(group.className).toMatch(/ui-flex\b/);
    unmount();

    render(
      <>
        <h2 id="external-title">Colour theme</h2>
        <p id="external-note">Saved here.</p>
        <ThemeSelector labelledBy="external-title" describedBy="external-note" />
      </>,
    );
    expect(screen.getByRole('radiogroup', { name: 'Colour theme' })).toHaveAccessibleDescription('Saved here.');
  });

  it('spreads the ink from the pointer, or from the option center for the keyboard', async () => {
    const vt = installViewTransitionFakes();
    try {
      render(<ThemeSelector />);
      const ink = screen.getByRole('radio', { name: 'Ink' });
      fireEvent.click(ink, { detail: 1, clientX: 30, clientY: 40 });
      await act(() => flushMicrotasks());
      vt.transitions[0].settle();
      await act(() => flushMicrotasks());
      expect(vt.animate.mock.calls[0][0][0]).toMatchObject({ '--ink-x': '30px', '--ink-y': '40px' });

      const light = screen.getByRole('radio', { name: 'Light' });
      vi.spyOn(light, 'getBoundingClientRect').mockReturnValue({
        x: 100, y: 10, width: 80, height: 40, left: 100, top: 10, right: 180, bottom: 50, toJSON: () => ({}),
      } as DOMRect);
      fireEvent.click(light, { detail: 0 });
      await act(() => flushMicrotasks());
      vt.transitions[1].settle();
      await act(() => flushMicrotasks());
      expect(vt.animate.mock.calls[2][0][0]).toMatchObject({ '--ink-x': '140px', '--ink-y': '30px' });
    } finally {
      for (const transition of vt.transitions) transition.finish();
      await act(() => flushMicrotasks());
      vt.restore();
    }
  });

  it.each([['disabled'], [null]])('renders nothing when data-ink-theme is %s', (flag) => {
    if (flag) root.setAttribute('data-ink-theme', flag);
    else root.removeAttribute('data-ink-theme');
    const { container } = render(
      <>
        <ThemeSelector label="Theme" />
        <ThemeQuickToggle />
      </>,
    );
    expect(container).toBeEmptyDOMElement();
  });
});

describe('ThemeQuickToggle', () => {
  let media: MatchMediaFake;

  beforeEach(() => {
    resetThemeStoreForTests();
    window.localStorage.clear();
    root.setAttribute('data-ink-theme', 'enabled');
    media = installMatchMedia(false);
  });

  afterEach(() => {
    cleanup();
    resetThemeStoreForTests();
    media.restore();
    root.removeAttribute('data-ink-theme');
    root.removeAttribute('data-theme');
    window.localStorage.clear();
  });

  it('is a 44px toggle from lg up that flips the rendered theme and returns to System', async () => {
    const user = userEvent.setup();
    render(<ThemeQuickToggle />);
    const toggle = screen.getByRole('button', { name: 'Ink theme' });
    expect(toggle).toHaveClass('hidden', 'lg:inline-flex', 'h-control-lg', 'w-control-lg');
    expect(toggle).toHaveAttribute('aria-pressed', 'false');

    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
    expect(root.getAttribute('data-theme')).toBe('ink');

    // Back to the light OS scheme: the override is dropped, not replaced by a pinned Light.
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('system');
    expect(root.getAttribute('data-theme')).toBe('light');
  });

  it('starts pressed when System resolves to Ink, pins Light, then returns to System', async () => {
    const user = userEvent.setup();
    media.setDark(true);
    render(<ThemeQuickToggle />);
    const toggle = screen.getByRole('button', { name: 'Ink theme' });
    expect(toggle).toHaveAttribute('aria-pressed', 'true');

    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('light');

    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('system');
  });
});
