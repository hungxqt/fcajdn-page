import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Link, MemoryRouter } from 'react-router-dom';
import { SiteFooter } from '../components/layout/SiteFooter';
import { ApiError } from '../lib/api';
import type { ContributionsConfigView } from '../types/api';
import { resetCommunityFeaturesForTests, useCommunityFeatures } from './useCommunityFeatures';

const { getConfig } = vi.hoisted(() => ({ getConfig: vi.fn() }));
vi.mock('../lib/contributionsApi', () => ({
  getContributionsConfig: (...args: unknown[]) => getConfig(...args),
}));

const ENABLED: ContributionsConfigView = { leaderboard_enabled: true, earliest_period: '2026-01', rules: [] };

function Status() {
  const { status, leaderboardEnabled } = useCommunityFeatures();
  return (
    <output aria-label="config status">
      {status}:{String(leaderboardEnabled)}
    </output>
  );
}

function renderApp() {
  return render(
    <MemoryRouter initialEntries={['/a']}>
      <Status />
      <SiteFooter />
      <Link to="/a">Go A</Link>
      <Link to="/b">Go B</Link>
    </MemoryRouter>,
  );
}

describe('useCommunityFeatures (AC 51)', () => {
  beforeEach(() => {
    resetCommunityFeaturesForTests();
    getConfig.mockReset();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-20T09:00:00Z'));
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('caches a successful response for the app session and shows the footer link', async () => {
    getConfig.mockResolvedValue(ENABLED);
    renderApp();
    expect(await screen.findByRole('link', { name: 'Leaderboard' })).toHaveAttribute('href', '/leaderboard');

    vi.setSystemTime(new Date('2026-12-20T10:00:00Z'));
    fireEvent.click(screen.getByRole('link', { name: 'Go B' }));
    fireEvent.click(screen.getByRole('link', { name: 'Go A' }));
    expect(screen.getByLabelText('config status')).toHaveTextContent('ready:true');
    // Two consumers (Status, SiteFooter) and three locations: one request.
    expect(getConfig).toHaveBeenCalledTimes(1);
  });

  it('keeps the link hidden when the switch is off', async () => {
    getConfig.mockResolvedValue({ leaderboard_enabled: false, earliest_period: null, rules: [] });
    renderApp();
    await waitFor(() => expect(screen.getByLabelText('config status')).toHaveTextContent('ready:false'));
    expect(screen.queryByRole('link', { name: 'Leaderboard' })).not.toBeInTheDocument();
  });

  it.each([
    ['a network error', new ApiError({ status: 0, code: 'network_error', description: 'offline' })],
    ['429', new ApiError({ status: 429, code: 'rate_limited', description: 'slow down' })],
    ['503', new ApiError({ status: 503, code: 'unavailable', description: 'down' })],
  ])('after %s hides the link and refetches on the first navigation 60 s later', async (_label, failure) => {
    getConfig.mockRejectedValueOnce(failure).mockResolvedValue(ENABLED);
    renderApp();
    await waitFor(() => expect(screen.getByLabelText('config status')).toHaveTextContent('failed:false'));
    expect(screen.queryByRole('link', { name: 'Leaderboard' })).not.toBeInTheDocument();

    vi.setSystemTime(new Date('2026-12-20T09:00:59Z'));
    fireEvent.click(screen.getByRole('link', { name: 'Go B' }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(getConfig).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('link', { name: 'Leaderboard' })).not.toBeInTheDocument();

    vi.setSystemTime(new Date('2026-12-20T09:01:01Z'));
    fireEvent.click(screen.getByRole('link', { name: 'Go A' }));
    expect(await screen.findByRole('link', { name: 'Leaderboard' })).toBeInTheDocument();
    expect(getConfig).toHaveBeenCalledTimes(2);
  });
});
