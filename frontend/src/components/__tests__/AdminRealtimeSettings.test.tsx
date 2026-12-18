import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdminRealtimeSettingsSection } from '../admin/AdminRealtimeSettingsSection';
import { RealtimeProvider } from '../../context/RealtimeContext';
import { ApiError } from '../../lib/api';
import { eventStreamManager } from '../../lib/eventStream';
import type { AdminRealtimeSettingsView } from '../../lib/realtimeApi';

const apiFetchMock = vi.fn();

vi.mock('../../lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../lib/api')>();
  return {
    ...actual,
    apiFetch: (...args: unknown[]) => apiFetchMock(...args),
  };
});

function buildSettings(overrides: Partial<AdminRealtimeSettingsView> = {}): AdminRealtimeSettingsView {
  const defaultModules = [
    {
      key: 'realtime.public_events',
      label: 'Public Events',
      description: 'Discovery and home event lists.',
      enabled: true,
      effective_enabled: true,
      updated_at: '2026-12-15T10:00:00Z',
      updated_by_user_id: 'admin-1',
    },
    {
      key: 'realtime.live_qa',
      label: 'Live Q&A & Polls',
      description: 'Event questions and live polls.',
      enabled: true,
      effective_enabled: true,
      updated_at: null,
      updated_by_user_id: null,
    },
  ];
  const modules = overrides.modules ?? defaultModules;
  const globalEnabled = overrides.enabled ?? true;
  return {
    enabled: globalEnabled,
    enabled_module_count:
      overrides.enabled_module_count ??
      modules.filter((m) => m.effective_enabled).length,
    disabled_module_count:
      overrides.disabled_module_count ??
      modules.filter((m) => !m.effective_enabled).length,
    active_connections: overrides.active_connections ?? 4,
    version: overrides.version ?? 2,
    updated_at: overrides.updated_at ?? '2026-12-15T10:00:00Z',
    updated_by_user_id: overrides.updated_by_user_id ?? 'admin-1',
    modules,
    recent_audits: overrides.recent_audits ?? [],
  };
}

function renderSection() {
  return render(
    <RealtimeProvider>
      <AdminRealtimeSettingsSection />
    </RealtimeProvider>,
  );
}

describe('AdminRealtimeSettingsSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    eventStreamManager.reset();
    Object.defineProperty(window, 'innerWidth', {
      configurable: true,
      writable: true,
      value: 1280,
    });
  });

  it('renders native checkbox switch controls, updates global & module flags cleanly, and records audit rows', async () => {
    const user = userEvent.setup();
    let current = buildSettings();

    apiFetchMock.mockImplementation(async (path: string, opts?: { method?: string; body?: string }) => {
      if (path === '/api/v1/config/realtime') {
        return {
          enabled: current.enabled,
          modules: Object.fromEntries(current.modules.map((m) => [m.key, m.effective_enabled])),
          version: current.version,
        };
      }
      if (path === '/api/v1/admin/settings/realtime' && (!opts?.method || opts.method === 'GET')) {
        return current;
      }
      if (path === '/api/v1/admin/settings/realtime' && opts?.method === 'PATCH') {
        const patch = (typeof opts.body === 'string'
          ? JSON.parse(opts.body)
          : opts.body) as { enabled?: boolean; modules?: Record<string, boolean> };
        const nextGlobal = patch.enabled ?? current.enabled;
        const nextModules = current.modules.map((m) => {
          const nextRaw = patch.modules?.[m.key] ?? m.enabled;
          return {
            ...m,
            enabled: nextRaw,
            effective_enabled: nextGlobal && nextRaw,
          };
        });
        current = buildSettings({
          enabled: nextGlobal,
          modules: nextModules,
          version: current.version + 1,
          recent_audits: [
            {
              id: 'aud-1',
              actor_user_id: 'admin-1',
              actor_name: 'Root Admin',
              actor_email: 'admin@example.test',
              created_at: '2026-12-15T10:10:00Z',
              changes: [
                {
                  key: patch.enabled !== undefined ? 'realtime.enabled' : 'realtime.live_qa',
                  old_value: true,
                  new_value: false,
                },
              ],
            },
          ],
        });
        return current;
      }
      throw new ApiError({ status: 404, code: 'not_found', description: 'Unexpected endpoint' });
    });

    renderSection();

    const globalSwitch = (await screen.findByRole('switch', {
      name: /Enable Realtime Updates/i,
    })) as HTMLInputElement;
    expect(globalSwitch.tagName).toBe('INPUT');
    expect(globalSwitch.type).toBe('checkbox');
    expect(globalSwitch.checked).toBe(true);
    expect(screen.getAllByRole('switch')).toHaveLength(3);

    // Toggle global switch OFF -> displays paused global banner and preserves stored module switch states.
    await user.click(globalSwitch);
    expect(
      await screen.findByText(/Global Realtime is currently disabled/i),
    ).toBeInTheDocument();
    expect(screen.getAllByText('Paused by global off')).toHaveLength(2);
    expect(screen.getByRole('heading', { name: /Realtime configuration history/i })).toBeInTheDocument();

    // Toggle global switch BACK ON -> Disable All / Enable All Modules buttons work cleanly.
    await user.click(screen.getByRole('switch', { name: /Enable Realtime Updates/i }));
    await user.click(screen.getByRole('button', { name: 'Disable All Modules' }));

    const liveQaSwitch = screen.getByRole('switch', {
      name: /Live Q&A & Polls/i,
    }) as HTMLInputElement;
    expect(liveQaSwitch.checked).toBe(false);

    await user.click(screen.getByRole('button', { name: 'Enable All Modules' }));
    expect(
      (screen.getByRole('switch', { name: /Live Q&A & Polls/i }) as HTMLInputElement).checked,
    ).toBe(true);
  });

  it('shows load error without fake switches on GET 500 and displays accessible alert on PATCH failure', async () => {
    const user = userEvent.setup();
    apiFetchMock.mockImplementation(async (path: string, opts?: { method?: string }) => {
      if (path === '/api/v1/config/realtime') {
        return { enabled: true, modules: { 'realtime.live_qa': true }, version: 1 };
      }
      if (path === '/api/v1/admin/settings/realtime' && (!opts?.method || opts.method === 'GET')) {
        throw new ApiError({ status: 500, code: 'internal', description: 'DB unavailable' });
      }
      throw new ApiError({ status: 403, code: 'forbidden', description: 'MFA required' });
    });

    renderSection();
    expect(await screen.findByText(/Could not load realtime settings\./i)).toBeInTheDocument();
    expect(screen.queryByRole('switch')).toBeNull();

    // Next attempt succeeds GET, fails PATCH -> surfaces destructive alert without fake switch flip.
    const valid = buildSettings();
    apiFetchMock.mockImplementation(async (path: string, opts?: { method?: string }) => {
      if (path === '/api/v1/config/realtime') {
        return { enabled: true, modules: { 'realtime.live_qa': true }, version: 1 };
      }
      if (path === '/api/v1/admin/settings/realtime' && (!opts?.method || opts.method === 'GET')) {
        return valid;
      }
      throw new ApiError({ status: 403, code: 'forbidden', description: 'MFA required' });
    });

    await user.click(screen.getByRole('button', { name: /Try again/i }));
    const globalSwitch = (await screen.findByRole('switch', {
      name: /Enable Realtime Updates/i,
    })) as HTMLInputElement;
    await user.click(globalSwitch);

    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText(/You do not have permission to do this/i)).toBeInTheDocument();
    expect(globalSwitch.checked).toBe(true);
  });
});
