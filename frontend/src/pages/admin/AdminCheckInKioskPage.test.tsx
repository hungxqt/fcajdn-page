import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from '@/components/ui/shadcn/toast';
import * as authContext from '@/context/AuthContext';
import * as api from '@/lib/api';
import * as kioskApi from '@/lib/kioskApi';
import * as offlineStore from '@/lib/offlineCheckInStore';
import * as offlineSession from '@/lib/offlineSession';
import {
  actAs,
  checkedInReport,
  installOfflineTestEnvironment,
  makePack,
  OWNER_A,
  pendingRecordsOf,
  TICKET_CODES,
  uninstallOfflineTestEnvironment,
  type OfflineTestEnvironment,
} from '@/lib/__tests__/offlineTestUtils';
import type { CheckInResponse, KioskConfigView } from '@/types/api';
import { AdminCheckInKioskPage } from './AdminCheckInKioskPage';

const mocks = vi.hoisted(() => ({
  apiFetch: vi.fn(),
  getEventCheckInPack: vi.fn(),
  syncEventCheckIns: vi.fn(),
  getKioskConfig: vi.fn(),
  lockKioskSession: vi.fn(),
  unlockKioskSession: vi.fn(),
  lookupKioskGuests: vi.fn(),
  getSingleEventBadge: vi.fn(),
  setKioskLockedEventId: vi.fn(),
  logout: vi.fn(),
}));

vi.mock('qr-scanner', () => ({
  default: class {
    start = vi.fn().mockResolvedValue(undefined);
    stop = vi.fn();
    destroy() {}
    async hasFlash() {
      return false;
    }
    toggleFlash = vi.fn();
    isFlashOn() {
      return false;
    }
  },
}));

function makeKioskConfig(overrides: Partial<KioskConfigView> = {}): KioskConfigView {
  return {
    event: {
      id: 'ev-1',
      title: 'Da Nang Cloud Meetup',
      status: 'published',
      starts_at: '2026-12-05T08:00:00Z',
      ends_at: '2026-12-05T12:00:00Z',
      check_in_opens_at: '2026-12-05T06:00:00Z',
      check_in_closes_at: '2026-12-05T12:00:00Z',
      sync_closes_at: '2026-12-06T12:00:00Z',
    },
    has_exit_pin: true,
    pin_set_at: '2026-12-05T05:00:00Z',
    auto_reset_seconds: 3,
    allow_manual_lookup: true,
    allow_badge_print: true,
    default_badge_layout: 'a4_8up',
    session_locked_to_event: false,
    ...overrides,
  };
}

function authValue(): ReturnType<typeof authContext.useAuth> {
  return {
      user: {
        id: 'admin-1',
        email: 'admin@example.test',
        name: 'Admin User',
        role: 'admin',
        status: 'active',
        email_verified: true,
        created_at: '2026-01-01T00:00:00Z',
        email_ownership: { status: 'proven', verified_at: '2026-01-01T00:00:00Z' },
        verification: { status: 'verified', method: 'email_link', verified_at: '2026-01-01T00:00:00Z' },
        pending_email_change: null,
        avatar_version: '0',
        avatar: null,
        has_password: true,
        mfa_enabled: true,
        mfa_enabled_at: '2026-01-01T00:00:00Z',
        headline: null,
        default_speaker_bio: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
        technical_interests: [],
        personalization_enabled: true,
        profile: {
          occupation_status: null,
          school_name: null,
          cloud_experience_band: null,
          company_name: null,
          job_title: null,
          linkedin_url: null,
          facebook_url: null,
          complete: true,
          missing_fields: [],
        },
      },
      status: 'authenticated',
      authPhase: 'authenticated',
      loading: false,
      sessionError: null,
      suspendedReason: null,
      deactivatedReason: null,
      adminMfaEnrollmentRequired: false,
      googleOAuthEnabled: false,
      mfaPending: false,
      kioskLockedEventId: null,
      setKioskLockedEventId: mocks.setKioskLockedEventId,
      isAdmin: true,
      login: vi.fn(),
      completeMfaLogin: vi.fn(),
      completePasskeyLogin: vi.fn(),
      reconcilePasskeyLogin: vi.fn(),
      register: vi.fn(),
      logout: mocks.logout,
      logoutAll: vi.fn(),
      refreshUser: vi.fn(),
      setUserDirectly: vi.fn(),
      clearSuspendedFlag: vi.fn(),
      clearDeactivatedFlag: vi.fn(),
      multiAccountEnabled: false,
      accountChooserState: false,
      accounts: null,
      accountsOutOfSync: false,
      switchingAccountId: null,
      refreshAccounts: vi.fn(),
      switchAccount: vi.fn(),
      requestAccountVerification: vi.fn(),
      removeAccount: vi.fn(),
      logoutAllAccounts: vi.fn(),
      signOutCurrent: vi.fn(),
      regroupAccounts: vi.fn(),
      checkAddAccountAvailable: vi.fn(),
      finishPasskeyAccountEntry: vi.fn(),
  } as ReturnType<typeof authContext.useAuth>;
}

function installKioskMocks(auth: Partial<ReturnType<typeof authContext.useAuth>> = {}) {
  vi.spyOn(authContext, 'useAuth').mockReturnValue({ ...authValue(), ...auth });

  vi.spyOn(kioskApi, 'getKioskConfig').mockImplementation(mocks.getKioskConfig);
  vi.spyOn(kioskApi, 'lockKioskSession').mockImplementation(mocks.lockKioskSession);
  vi.spyOn(kioskApi, 'unlockKioskSession').mockImplementation(mocks.unlockKioskSession);
  vi.spyOn(kioskApi, 'lookupKioskGuests').mockImplementation(mocks.lookupKioskGuests);
  vi.spyOn(kioskApi, 'getSingleEventBadge').mockImplementation(mocks.getSingleEventBadge);
  vi.spyOn(api, 'apiFetch').mockImplementation(mocks.apiFetch);
  vi.spyOn(api, 'getEventCheckInPack').mockImplementation(mocks.getEventCheckInPack);
  vi.spyOn(api, 'syncEventCheckIns').mockImplementation(mocks.syncEventCheckIns);

  mocks.getKioskConfig.mockResolvedValue(makeKioskConfig());
  mocks.getEventCheckInPack.mockRejectedValue(new Error('skip'));
  mocks.apiFetch.mockImplementation(async (path: string) => {
    if (path.endsWith('/check-ins/progress')) {
      return {
        checked_in_attendees: 1,
        confirmed_attendees: 10,
        checked_in_speakers: 0,
        approved_speakers: 2,
      };
    }
    if (path.endsWith('/check-ins')) {
      const res: CheckInResponse = {
        result: 'checked_in',
        ticket_id: '7A2F9C10BD63E08452AC',
        participant: { name: 'Tran Minh', type: 'attendee' },
        check_in: {
          id: 'ci-1',
          checked_in_at: '2026-12-05T08:01:00Z',
          method: 'manual',
          checked_in_by: { id: 'staff-1', name: 'Staff' },
        },
      };
      return res;
    }
    return {};
  });
}

describe('AdminCheckInKioskPage', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    installKioskMocks();
    vi.spyOn(offlineStore, 'loadOfflinePack').mockResolvedValue(null);
    vi.spyOn(offlineStore, 'countOwnPending').mockResolvedValue(0);
    vi.spyOn(offlineStore, 'saveOfflinePack').mockResolvedValue({
      eventId: 'ev-1',
      downloadedAt: '2026-12-05T07:00:00Z',
      generatedAt: '2026-12-05T07:00:00Z',
      totalEntries: 1,
      pendingSyncCount: 0,
      syncClosesAt: '2026-12-06T12:00:00Z',
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    cleanup();
  });

  it('auto-resets guest PII on configured countdown timer and immediately on visibilitychange', async () => {
    render(
      <MemoryRouter initialEntries={['/admin/check-in/kiosk?event=ev-1']}>
        <Routes>
          <Route path="/admin/check-in/kiosk" element={<AdminCheckInKioskPage />} />
        </Routes>
      </MemoryRouter>,
    );

    // Drain async config promise.
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.getByRole('heading', { name: 'Da Nang Cloud Meetup' })).toBeInTheDocument();

    const ticketInput = screen.getByLabelText(/Focus here for USB barcode scanner/i);
    fireEvent.change(ticketInput, { target: { value: '7A2F9C10BD63E08452AC' } });
    fireEvent.submit(ticketInput.closest('form')!);

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(screen.getByTestId('kiosk-result-overlay')).toBeInTheDocument();
    expect(screen.getByText(/Welcome, Tran Minh!/i)).toBeInTheDocument();

    // Auto-reset clears attendee PII after 3 seconds.
    act(() => {
      vi.advanceTimersByTime(3100);
    });
    expect(screen.queryByTestId('kiosk-result-overlay')).not.toBeInTheDocument();
    expect(screen.queryByText(/Welcome, Tran Minh!/i)).not.toBeInTheDocument();

    // Re-submit ticket then simulate tab switch (`visibilitychange` -> hidden).
    fireEvent.change(ticketInput, { target: { value: 'EH1:7A2F9C10BD63E08452AC' } });
    fireEvent.submit(ticketInput.closest('form')!);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(screen.getByTestId('kiosk-result-overlay')).toBeInTheDocument();

    Object.defineProperty(document, 'visibilityState', {
      value: 'hidden',
      configurable: true,
    });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    expect(screen.queryByTestId('kiosk-result-overlay')).not.toBeInTheDocument();
  });
});

/**
 * ADR-multi-account 3.10.8: the kiosk's "Clear attendee list & sign out" and the unlock option
 * purge the attendee list only; pending check-ins stay with their owner (R7). Online, the kiosk
 * syncs them before signing out; offline, it says how many stay and until when.
 */
describe('AdminCheckInKioskPage offline records (MA-T12-06, MA-T13-17)', () => {
  const EVENT = 'ev-1';
  let env: OfflineTestEnvironment;

  beforeEach(async () => {
    env = installOfflineTestEnvironment(new Date().toISOString(), { realClock: true });
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    installKioskMocks({ kioskLockedEventId: EVENT, user: { ...authValue().user!, id: OWNER_A } });
    mocks.logout.mockResolvedValue('signed_out');
    mocks.getKioskConfig.mockResolvedValue(makeKioskConfig({ session_locked_to_event: true }));
    mocks.syncEventCheckIns.mockImplementation(async (_eventId: string, payload: unknown) => checkedInReport(payload));
    actAs(OWNER_A);
    offlineSession.noteOwnerSessionExpiry(OWNER_A, 8 * 3600);
    await offlineStore.saveOfflinePack(await makePack(EVENT, Date.now()));
    for (const code of TICKET_CODES.slice(0, 2)) {
      await offlineStore.verifyOfflineCredential(EVENT, { method: 'manual', ticket_id: code }, { id: OWNER_A, name: 'Staff' });
    }
  });

  afterEach(() => {
    cleanup();
    uninstallOfflineTestEnvironment();
    vi.restoreAllMocks();
  });

  function renderKiosk() {
    render(
      <MemoryRouter initialEntries={['/admin/check-in/kiosk?event=ev-1']}>
        <Routes>
          <Route path="/admin/check-in/kiosk" element={<AdminCheckInKioskPage />} />
          <Route path="/admin/check-in" element={<p>Check-in console</p>} />
          <Route path="/login" element={<p>Login page</p>} />
        </Routes>
      </MemoryRouter>,
    );
  }

  async function openLockModal() {
    expect(await screen.findByText('2 pending sync')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Unlock kiosk/ }));
    return screen.findByRole('dialog', { name: /Unlock Kiosk/ });
  }

  it('MA-T12-06 / MA-T13-17: offline, "Clear attendee list & sign out" purges the roster, keeps the records and says so', async () => {
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const info = vi.spyOn(toast, 'info');
    renderKiosk();
    const modal = await openLockModal();
    expect(within(modal).getByText('Clear offline attendee list on unlock')).toBeInTheDocument();
    // A locked kiosk offers no way to discard pending check-ins.
    expect(within(modal).queryByRole('button', { name: /discard/i })).toBeNull();

    fireEvent.click(within(modal).getByRole('button', { name: 'Clear attendee list & sign out' }));
    await waitFor(() => expect(mocks.logout).toHaveBeenCalledWith({ skipOfflineGuard: true }));
    expect(env.data.get('rosters')?.size ?? 0).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
    expect(mocks.syncEventCheckIns).not.toHaveBeenCalled();
    expect(info).toHaveBeenCalledWith(
      expect.stringMatching(/^2 check-ins stay on this device for this account until it signs in again, before .+\.$/),
    );
  });

  it('MA-T13-17: online, the kiosk syncs the records before it signs out', async () => {
    renderKiosk();
    const modal = await openLockModal();
    fireEvent.click(within(modal).getByRole('button', { name: 'Clear attendee list & sign out' }));
    await waitFor(() => expect(mocks.logout).toHaveBeenCalledTimes(1));
    expect(mocks.syncEventCheckIns).toHaveBeenCalledTimes(1);
    expect(mocks.syncEventCheckIns.mock.invocationCallOrder[0]).toBeLessThan(mocks.logout.mock.invocationCallOrder[0]);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(0);
    expect(env.data.get('rosters')?.size ?? 0).toBe(0);
    expect(await screen.findByText('Login page')).toBeInTheDocument();
  });

  it('MA-T13-17: "Clear offline attendee list on unlock" clears the roster only', async () => {
    mocks.unlockKioskSession.mockResolvedValue(undefined);
    renderKiosk();
    const modal = await openLockModal();
    expect(within(modal).getByRole('checkbox', { name: 'Clear offline attendee list on unlock' })).toBeChecked();
    fireEvent.change(within(modal).getByLabelText('Exit PIN (6 to 8 digits)'), { target: { value: '123456' } });
    fireEvent.click(within(modal).getByRole('button', { name: 'Unlock kiosk' }));
    expect(await screen.findByText('Check-in console')).toBeInTheDocument();
    expect(env.data.get('rosters')?.size ?? 0).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
    expect(mocks.syncEventCheckIns).not.toHaveBeenCalled();
  });
});