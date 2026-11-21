import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { HeroVideoSection } from './HeroVideoSection';

const authState = vi.hoisted(() => ({ signedIn: false }));

vi.mock('@/context/AuthContext', () => ({
  useAuth: () => ({ user: authState.signedIn ? { id: 'user-1' } : null }),
}));

type MediaPreferences = {
  mobile?: boolean;
  reducedMotion?: boolean;
};

function setMediaPreferences({ mobile = false, reducedMotion = false }: MediaPreferences = {}) {
  vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
    matches: query.includes('max-width') ? mobile : reducedMotion,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  })));
}

function renderHero() {
  return render(<MemoryRouter><HeroVideoSection /></MemoryRouter>);
}

beforeEach(() => {
  authState.signedIn = false;
  setMediaPreferences();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('HeroVideoSection', () => {
  it('renders the desktop video with WebM and MP4 sources', () => {
    const { container } = renderHero();
    const video = container.querySelector('video');

    expect(video).toBeInTheDocument();
    expect(video).toHaveAttribute('autoplay');
    expect(video).toHaveAttribute('loop');
    expect(video).toHaveAttribute('playsinline');
    expect(video?.querySelectorAll('source')).toHaveLength(2);
    expect(video?.querySelector('source[type="video/webm"]')).toHaveAttribute('src', '/media/hero-loop.webm');
    expect(video?.querySelector('source[type="video/mp4"]')).toHaveAttribute('src', '/media/hero-loop.mp4');
  });

  it.each([
    ['mobile', { mobile: true }],
    ['reduced motion', { reducedMotion: true }],
  ])('renders only the poster under %s preferences', (_name, preferences) => {
    setMediaPreferences(preferences);
    const { container } = renderHero();

    expect(container.querySelector('video')).not.toBeInTheDocument();
    expect(container.querySelector('picture img')).toHaveAttribute('src', '/media/hero-poster.jpg');
    expect(screen.queryByRole('button', { name: /background video/i })).not.toBeInTheDocument();
  });

  it('renders only the poster when the browser requests data savings', () => {
    Object.defineProperty(navigator, 'connection', {
      configurable: true,
      value: {
        saveData: true,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      },
    });

    const { container } = renderHero();
    expect(container.querySelector('video')).not.toBeInTheDocument();
    expect(container.querySelector('picture img')).toHaveAttribute('src', '/media/hero-poster.jpg');

    delete (navigator as Navigator & { connection?: unknown }).connection;
  });

  it('pauses and resumes the video while updating the toggle label', async () => {
    const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => undefined);
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    renderHero();

    const toggle = screen.getByRole('button', { name: 'Pause background video' });
    fireEvent.click(toggle);
    expect(pause).toHaveBeenCalledOnce();
    expect(screen.getByRole('button', { name: 'Play background video' })).toHaveAttribute('aria-pressed', 'true');

    fireEvent.click(screen.getByRole('button', { name: 'Play background video' }));
    expect(play).toHaveBeenCalledOnce();
    expect(await screen.findByRole('button', { name: 'Pause background video' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('uses the signed-out registration action and secure Facebook link', () => {
    renderHero();

    expect(screen.getByRole('link', { name: 'Create account' })).toHaveAttribute('href', '/register');
    const facebook = screen.getByRole('link', { name: /FCAJ Da Nang.*opens in a new tab/i });
    expect(facebook).toHaveAttribute('href', 'https://www.facebook.com/groups/1829595901579920');
    expect(facebook).toHaveAttribute('target', '_blank');
    expect(facebook).toHaveAttribute('rel', 'noopener noreferrer');
  });

  it('uses the events action for a signed-in visitor', () => {
    authState.signedIn = true;
    renderHero();

    expect(screen.getByRole('link', { name: 'Browse events' })).toHaveAttribute('href', '/events');
  });
});
