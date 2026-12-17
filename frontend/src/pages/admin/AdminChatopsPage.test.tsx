import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type {
  ChatopsDeliveryView,
  ChatopsEndpointView,
  EventView,
  UserView,
} from '../../types/api';
import { AdminChatopsPage } from './AdminChatopsPage';
import { AdminEventDetailView } from './event-detail/AdminEventDetailView';
import * as adminAuth from '../../components/admin/useSafeAuthUser';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

const SAMPLE_DISCORD_ENDPOINT: ChatopsEndpointView = {
  id: 'ep-discord-1',
  name: 'Organizers #ops-alerts',
  provider: 'discord',
  event_id: null,
  event_title: null,
  secret_hint: '****9f2a',
  telegram_chat_id: null,
  telegram_thread_id: null,
  enabled_triggers: ['speaker_submission_received', 'pending_cfp_threshold'],
  threshold_config: {
    pending_reg: 10,
    pending_cfp: 5,
    stale_hours: 48,
    capacity_pcts: [80, 90, 100],
    email_failed_1h: null,
    seat_release_1h: null,
  },
  is_enabled: true,
  consecutive_failures: 0,
  auto_disabled_reason: null,
  last_delivery_at: '2026-12-05T07:00:00Z',
  created_at: '2026-12-01T00:00:00Z',
  updated_at: '2026-12-05T07:00:00Z',
};

const SAMPLE_TELEGRAM_DISABLED: ChatopsEndpointView = {
  id: 'ep-tg-2',
  name: 'Check-in Squad Telegram',
  provider: 'telegram',
  event_id: 'ev-1',
  event_title: 'Cloud Day Da Nang',
  secret_hint: '****bot1',
  telegram_chat_id: -1001234567890,
  telegram_thread_id: 42,
  enabled_triggers: ['event_capacity_threshold', 'high_volume_seat_release'],
  threshold_config: {
    pending_reg: null,
    pending_cfp: null,
    stale_hours: null,
    capacity_pcts: [80, 95],
    email_failed_1h: null,
    seat_release_1h: 12,
  },
  is_enabled: false,
  consecutive_failures: 5,
  auto_disabled_reason: 'HTTP 404 Not Found',
  last_delivery_at: '2026-12-05T06:55:00Z',
  created_at: '2026-12-01T00:00:00Z',
  updated_at: '2026-12-05T06:55:00Z',
};

const SAMPLE_DELIVERY: ChatopsDeliveryView = {
  id: 'del-1',
  endpoint_id: 'ep-discord-1',
  endpoint_name: 'Organizers #ops-alerts',
  provider: 'discord',
  event_id: 'ev-1',
  event_title: 'Cloud Day Da Nang',
  trigger_type: 'chatops_test',
  status: 'sent',
  attempt_count: 1,
  max_attempts: 5,
  http_status: 204,
  error_code: null,
  error_summary: null,
  next_attempt_at: '2026-12-05T07:05:00Z',
  sent_at: '2026-12-05T07:05:01Z',
  created_at: '2026-12-05T07:05:00Z',
};

const SAMPLE_EVENT_LIST = {
  data: [
    {
      id: 'ev-1',
      title: 'Cloud Day Da Nang',
      status: 'published',
      starts_at: '2027-08-15T02:00:00Z',
      ends_at: '2027-08-15T06:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
      location: {
        type: 'in_person',
        venue_name: 'Hall A',
        venue_address: 'Da Nang',
        online_url: null,
      },
      capacity: 100,
      registered_count: 80,
      seats_remaining: 20,
      approved_speaker_count: 2,
      max_speakers: 5,
      banner_version: '0',
      banner: null,
      has_recap: false,
      has_recording: false,
      series: null,
      topic_tags: [],
      qa_enabled: true,
      networking_directory_enabled: true,
      live_engagement_enabled: true,
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
    },
  ],
  meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
};

describe('AdminChatopsPage', () => {
  let cspViolations: SecurityPolicyViolationEvent[] = [];
  const onCspViolation = (e: Event) => {
    cspViolations.push(e as SecurityPolicyViolationEvent);
  };

  beforeEach(() => {
    setCsrfToken('csrf-chatops-admin');
    cspViolations = [];
    window.addEventListener('securitypolicyviolation', onCspViolation);
  });

  afterEach(() => {
    window.removeEventListener('securitypolicyviolation', onCspViolation);
    expect(cspViolations).toHaveLength(0);
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  it('lists endpoints with masked hints, enforces provider/scope modal rules, and supports write-only secret rotation', async () => {
    const createBodies: unknown[] = [];
    const patchBodies: Array<{ url: string; body: unknown }> = [];
    let endpoints = [SAMPLE_DISCORD_ENDPOINT, SAMPLE_TELEGRAM_DISABLED];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.startsWith('/api/v1/admin/events')) {
        return jsonResponse(SAMPLE_EVENT_LIST);
      }
      if (url.startsWith('/api/v1/admin/chatops/endpoints') && method === 'GET') {
        return jsonResponse({ endpoints, max_endpoints: 20, chatops_enabled: true });
      }
      if (url === '/api/v1/admin/chatops/endpoints' && method === 'POST') {
        const parsed = JSON.parse(String(init?.body ?? '{}'));
        createBodies.push(parsed);
        const created: ChatopsEndpointView = {
          ...SAMPLE_DISCORD_ENDPOINT,
          id: 'ep-tg-created',
          name: parsed.name,
          provider: parsed.provider,
          event_id: parsed.event_id ?? null,
          event_title: parsed.event_id ? 'Cloud Day Da Nang' : null,
          secret_hint: '****8877',
          telegram_chat_id: parsed.telegram_chat_id ?? null,
          telegram_thread_id: parsed.telegram_thread_id ?? null,
          enabled_triggers: parsed.enabled_triggers,
          auto_disabled_reason: null,
        };
        endpoints = [...endpoints, created];
        return jsonResponse(created, 201);
      }
      if (url.startsWith('/api/v1/admin/chatops/endpoints/') && method === 'PATCH') {
        const parsed = JSON.parse(String(init?.body ?? '{}'));
        patchBodies.push({ url, body: parsed });
        endpoints = endpoints.map((ep) =>
          url.endsWith(`/${ep.id}`)
            ? {
                ...ep,
                name: parsed.name ?? ep.name,
                is_enabled: parsed.is_enabled ?? ep.is_enabled,
                auto_disabled_reason:
                  parsed.is_enabled === true ? null : ep.auto_disabled_reason,
                consecutive_failures:
                  parsed.is_enabled === true ? 0 : ep.consecutive_failures,
              }
            : ep,
        );
        const updated = endpoints.find((ep) => url.endsWith(`/${ep.id}`))!;
        return jsonResponse(updated);
      }
      return jsonResponse({});
    });

    render(
      <MemoryRouter initialEntries={['/admin/chatops']}>
        <Routes>
          <Route path="/admin/chatops" element={<AdminChatopsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Organizers #ops-alerts')).toBeInTheDocument();
    expect(screen.getByText('****9f2a')).toBeInTheDocument();
    expect(
      screen.getByText(/1 endpoint was auto-disabled by the circuit breaker/i),
    ).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('discord.com/api/webhooks/real-secret');

    // Open Create modal and switch providers + scope rules.
    fireEvent.click(screen.getByRole('button', { name: /Add webhook endpoint/i }));
    const dialog = screen.getByRole('dialog');

    fireEvent.change(within(dialog).getByLabelText(/Provider/i), {
      target: { value: 'slack' },
    });
    expect(
      within(dialog).getByLabelText(/Slack webhook URL/i, { selector: 'input' }),
    ).toBeInTheDocument();
    expect(within(dialog).queryByLabelText(/Telegram chat ID/i)).not.toBeInTheDocument();

    fireEvent.change(within(dialog).getByLabelText(/Provider/i), {
      target: { value: 'telegram' },
    });
    expect(
      within(dialog).getByLabelText(/Telegram bot token/i, { selector: 'input' }),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/Telegram chat ID/i)).toBeInTheDocument();
    expect(
      within(dialog).queryByLabelText(/webhook URL/i, { selector: 'input' }),
    ).not.toBeInTheDocument();

    // Scoping to a single event must disable global-only email_delivery_spike.
    fireEvent.change(within(dialog).getByLabelText(/Event scope/i), {
      target: { value: 'ev-1' },
    });
    const emailSpikeCheckbox = within(dialog).getByLabelText(
      /Email delivery failure spike \(global only\)/i,
    );
    expect(emailSpikeCheckbox).toBeDisabled();

    fireEvent.change(within(dialog).getByLabelText(/Endpoint name/i), {
      target: { value: 'Cloud Day Telegram Ops' },
    });
    fireEvent.change(
      within(dialog).getByLabelText(/Telegram bot token/i, { selector: 'input' }),
      {
        target: { value: '998877:bot-secret-token' },
      },
    );
    fireEvent.change(within(dialog).getByLabelText(/Telegram chat ID/i), {
      target: { value: '-100998877' },
    });

    fireEvent.click(within(dialog).getByRole('button', { name: /Create endpoint/i }));

    await waitFor(() => {
      expect(createBodies).toHaveLength(1);
    });
    expect(createBodies[0]).toMatchObject({
      name: 'Cloud Day Telegram Ops',
      provider: 'telegram',
      event_id: 'ev-1',
      telegram_bot_token: '998877:bot-secret-token',
      telegram_chat_id: -100998877,
    });
    expect(
      (createBodies[0] as { enabled_triggers: string[] }).enabled_triggers,
    ).not.toContain('email_delivery_spike');

    // Edit existing endpoint: credential input MUST start blank (write-only).
    fireEvent.click(screen.getByRole('button', { name: 'Edit Organizers #ops-alerts' }));
    const editDialog = screen.getByRole('dialog');
    const rotateWebhookInput = within(editDialog).getByLabelText(/Rotate webhook URL/i, {
      selector: 'input',
    });
    expect(rotateWebhookInput).toHaveValue('');
    expect(editDialog).toHaveTextContent('****9f2a');

    fireEvent.change(within(editDialog).getByLabelText(/Endpoint name/i), {
      target: { value: 'Organizers #ops-primary' },
    });
    fireEvent.click(within(editDialog).getByRole('button', { name: /Save changes/i }));

    await waitFor(() => {
      expect(patchBodies).toHaveLength(1);
    });
    // Omitting secret on edit must NOT overwrite saved encrypted secret.
    expect(patchBodies[0].body).not.toHaveProperty('webhook_url');
    expect(patchBodies[0].body).toMatchObject({ name: 'Organizers #ops-primary' });

    // Re-enable circuit-broken Telegram endpoint from alert banner CTA.
    fireEvent.click(screen.getAllByRole('button', { name: /Re-enable & rotate secret/i })[0]);
    const reEnableDialog = screen.getByRole('dialog');
    expect(
      within(reEnableDialog).getByLabelText(/Rotate Telegram bot token/i, { selector: 'input' }),
    ).toHaveValue('');
    expect(within(reEnableDialog).getByLabelText(/Endpoint enabled/i)).toBeChecked();
    fireEvent.click(within(reEnableDialog).getByRole('button', { name: /Save & re-enable/i }));

    await waitFor(() => {
      expect(patchBodies).toHaveLength(2);
    });
    expect(patchBodies[1].body).toMatchObject({ is_enabled: true });
  });

  it('sends test ping, deletes with confirmation, renders deliveries on desktop + mobile, and handles disabled state', async () => {
    let deleteCount = 0;
    let testPingCount = 0;
    let endpoints = [SAMPLE_DISCORD_ENDPOINT];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url.startsWith('/api/v1/admin/events')) {
        return jsonResponse(SAMPLE_EVENT_LIST);
      }
      if (url.startsWith('/api/v1/admin/chatops/endpoints') && method === 'GET') {
        return jsonResponse({ endpoints, max_endpoints: 20, chatops_enabled: true });
      }
      if (url === '/api/v1/admin/chatops/endpoints/ep-discord-1/test' && method === 'POST') {
        testPingCount += 1;
        return jsonResponse({ delivery: SAMPLE_DELIVERY });
      }
      if (url === '/api/v1/admin/chatops/endpoints/ep-discord-1' && method === 'DELETE') {
        deleteCount += 1;
        endpoints = [];
        return new Response(null, { status: 204 });
      }
      if (url.startsWith('/api/v1/admin/chatops/deliveries')) {
        return jsonResponse({
          data: [SAMPLE_DELIVERY],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
        });
      }
      return jsonResponse({});
    });

    const view = render(
      <MemoryRouter initialEntries={['/admin/chatops']}>
        <Routes>
          <Route path="/admin/chatops" element={<AdminChatopsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Organizers #ops-alerts')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Send test ping to Organizers #ops-alerts' }));
    await waitFor(() => {
      expect(testPingCount).toBe(1);
    });
    expect(
      await screen.findByText(/Test ping delivered to "Organizers #ops-alerts" \(HTTP 204\)/i),
    ).toBeInTheDocument();

    // Jump to delivery history tab via card button.
    fireEvent.click(screen.getByRole('button', { name: /Deliveries/i }));
    const region = await screen.findByRole('region', { name: 'ChatOps delivery history' });
    expect(within(region).getByRole('table')).toBeInTheDocument();
    expect(within(region).getByText('Manual test ping')).toBeInTheDocument();
    expect(within(region).getByText('HTTP 204')).toBeInTheDocument();

    // Verify mobile card fallback (<1024px) renders cleanly.
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((q: string) => ({
      matches: q.includes('max-width: 1023px'),
      media: q,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));
    view.unmount();
    render(
      <MemoryRouter initialEntries={['/admin/chatops?tab=deliveries']}>
        <Routes>
          <Route path="/admin/chatops" element={<AdminChatopsPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Attempts: 1 \/ 5/i)).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'ChatOps delivery history' })).not.toBeInTheDocument();
    window.matchMedia = originalMatchMedia;

    // Switch back to endpoints and test delete confirmation modal.
    fireEvent.mouseDown(screen.getByRole('tab', { name: /Endpoints/i }));
    fireEvent.click(screen.getByRole('tab', { name: /Endpoints/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Delete Organizers #ops-alerts' }));
    const confirmDialog = screen.getByRole('dialog');
    fireEvent.click(within(confirmDialog).getByRole('button', { name: /Delete endpoint/i }));
    await waitFor(() => {
      expect(deleteCount).toBe(1);
    });
    expect(await screen.findByText(/No ChatOps webhook endpoints configured/i)).toBeInTheDocument();
  });

  it('shows disabled banner when chatops_enabled is false', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/events')) return jsonResponse(SAMPLE_EVENT_LIST);
      if (url.startsWith('/api/v1/admin/chatops/endpoints')) {
        return jsonResponse({ endpoints: [], max_endpoints: 20, chatops_enabled: false });
      }
      return jsonResponse({});
    });

    render(
      <MemoryRouter initialEntries={['/admin/chatops']}>
        <Routes>
          <Route path="/admin/chatops" element={<AdminChatopsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText(/ChatOps webhook delivery is disabled/i),
    ).toBeInTheDocument();
    const create = screen.getAllByRole('button', { name: /Add webhook endpoint/i })[0];
    expect(create).toBeDisabled();
    expect(create).toHaveAccessibleDescription(/set CHATOPS_ENABLED=true/i);
  });

  it('shows Event ChatOps webhooks card on Event notifications tab ONLY for platform admins', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/chatops/endpoints')) {
        return jsonResponse({
          endpoints: [SAMPLE_TELEGRAM_DISABLED],
          max_endpoints: 20,
          chatops_enabled: true,
        });
      }
      if (url.includes('/announcements')) {
        return jsonResponse({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } });
      }
      return jsonResponse({});
    });

    const baseEvent: EventView = {
      id: 'ev-1',
      title: 'Cloud Day Da Nang',
      description: 'Event detail',
      selection_criteria_note: null,
      status: 'published',
      starts_at: '2027-08-15T02:00:00Z',
      ends_at: '2027-08-15T06:00:00Z',
      timezone: 'Asia/Ho_Chi_Minh',
      location: {
        type: 'in_person',
        venue_name: 'Hall A',
        venue_address: 'Da Nang',
        online_url: null,
      },
      capacity: 100,
      registered_count: 80,
      seats_remaining: 20,
      registration_opens_at: null,
      registration_closes_at: null,
      registration_window: { opens_at: null, closes_at: null, is_open: true },
      speaker_application_window: { enabled: true, closes_at: null, is_open: true },
      speaker_materials_closes_at: null,
      max_speakers: 5,
      approved_speaker_count: 2,
      banner_version: '0',
      banner: null,
      published_at: '2026-12-01T00:00:00Z',
      cancelled_at: null,
      cancellation_reason: null,
      has_recap: false,
      has_recording: false,
      recap_markdown: null,
      recording_url: null,
      series: null,
      topic_tags: [],
      qa_enabled: true,
      qa_require_check_in: false,
      networking_directory_enabled: true,
      live_engagement_enabled: true,
      intake_questions: [],
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      viewer: null,
    };

    const makeModel = (role: 'admin' | 'user') => ({
      event: baseEvent,
      user: { id: 'u-1', role } as UserView,
      activeTab: 'notifications' as const,
      setActiveTab: vi.fn(),
      loading: false,
      errorMsg: null,
      regs: null,
      regsLoading: false,
      subs: null,
      subsLoading: false,
      notifSummary: null,
      stats: { pendingRegs: 0, pendingSubs: 0, approvedSpeakers: 2 },
      bannerPreviewUrl: null,
      bannerActionBusy: false,
      actionBusy: false,
      actionMsg: null,
      setActionMsg: vi.fn(),
      actionError: null,
      publishOpen: false,
      setPublishOpen: vi.fn(),
      cancelOpen: false,
      setCancelOpen: vi.fn(),
      cancelReason: '',
      setCancelReason: vi.fn(),
      cancelError: null,
      setCancelError: vi.fn(),
      deleteDraftOpen: false,
      setDeleteDraftOpen: vi.fn(),
      cloneOpen: false,
      setCloneOpen: vi.fn(),
      removeOpen: false,
      setRemoveOpen: vi.fn(),
      manualEmailOpen: false,
      setManualEmailOpen: vi.fn(),
      uploadBanner: vi.fn(),
      removeBanner: vi.fn(),
      confirmPublish: vi.fn(),
      confirmCancel: vi.fn(),
      confirmDeleteDraft: vi.fn(),
      reloadAll: vi.fn(),
      loadRegistrations: vi.fn(),
      loadSubmissions: vi.fn(),
    });

    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    const adminView = render(
      <MemoryRouter initialEntries={['/admin/events/ev-1?tab=notifications']}>
        <AdminEventDetailView model={makeModel('admin') as never} />
      </MemoryRouter>,
    );

    expect(await screen.findByText('Event ChatOps webhooks')).toBeInTheDocument();
    expect(await screen.findByText('Check-in Squad Telegram')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Manage ChatOps webhooks/i })).toHaveAttribute(
      'href',
      '/admin/chatops?event_id=ev-1',
    );
    adminView.unmount();

    await act(async () => {
      render(
        <MemoryRouter initialEntries={['/admin/events/ev-1?tab=notifications']}>
          <AdminEventDetailView model={makeModel('user') as never} />
        </MemoryRouter>,
      );
    });
    expect(screen.queryByText('Event ChatOps webhooks')).not.toBeInTheDocument();
  });
});
