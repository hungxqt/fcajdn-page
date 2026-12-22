import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminMultiAccountSettingsSection } from '../admin/AdminMultiAccountSettingsSection';

const SETTINGS_URL = '/api/v1/admin/settings/multi-account';

interface Server {
  enabled: boolean;
  patches: Array<Record<string, unknown>>;
  failPatch: boolean;
  failGet: boolean;
}

function installServer(initial: Partial<Server> = {}): Server {
  const server: Server = { enabled: false, patches: [], failPatch: false, failGet: false, ...initial };
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    const method = init?.method ?? 'GET';
    if (url === SETTINGS_URL && method === 'GET') {
      if (server.failGet) return Response.json({ error: 'not_found' }, { status: 404 });
      return Response.json({ enabled: server.enabled, updated_at: null });
    }
    if (url === SETTINGS_URL && method === 'PATCH') {
      const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
      server.patches.push(body);
      if (server.failPatch) return Response.json({ error: 'internal_error', description: 'boom' }, { status: 500 });
      server.enabled = body.enabled === true;
      return Response.json({ enabled: server.enabled, updated_at: '2026-12-20T03:00:00Z' });
    }
    return Response.json({ error: 'not_found' }, { status: 404 });
  });
  return server;
}

beforeEach(() => {
  clearCsrfToken();
  setCsrfToken('a.admin');
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  clearCsrfToken();
});

describe('AdminMultiAccountSettingsSection', () => {
  it('turns the flag on only after the confirmation; Cancel sends nothing', async () => {
    const server = installServer();
    render(<AdminMultiAccountSettingsSection />);

    const toggle = await screen.findByRole('switch', { name: 'Allow multiple accounts per browser' });
    expect(toggle).not.toBeChecked();
    expect(toggle).toHaveAccessibleDescription(/Up to 5 accounts per browser/);

    fireEvent.click(toggle);
    const confirm = await screen.findByRole('dialog', { name: 'Turn on multiple accounts per browser?' });
    fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(server.patches).toEqual([]);
    expect(toggle).not.toBeChecked();

    fireEvent.click(toggle);
    fireEvent.click(
      within(await screen.findByRole('dialog', { name: 'Turn on multiple accounts per browser?' })).getByRole('button', {
        name: 'Turn on',
      }),
    );
    await waitFor(() => expect(toggle).toBeChecked());
    expect(server.patches).toEqual([{ enabled: true }]);
    expect(screen.getByText('Multiple accounts per browser is now on.')).toBeInTheDocument();
    expect(screen.getByText(/Changed/)).toBeInTheDocument();
  });

  it('turning it off warns that nobody is signed out now; a failed save leaves the switch as it was', async () => {
    const server = installServer({ enabled: true, failPatch: true });
    render(<AdminMultiAccountSettingsSection />);

    const toggle = await screen.findByRole('switch', { name: 'Allow multiple accounts per browser' });
    expect(toggle).toBeChecked();
    fireEvent.click(toggle);
    const confirm = await screen.findByRole('dialog', { name: 'Turn off multiple accounts per browser?' });
    expect(confirm).toHaveTextContent(/Nobody is signed out now/);
    fireEvent.click(within(confirm).getByRole('button', { name: 'Turn off' }));

    expect(await screen.findByText('Could not save the multi-account setting')).toBeInTheDocument();
    expect(server.patches).toEqual([{ enabled: false }]);
    expect(toggle).toBeChecked();
  });

  it('shows a retry when the setting cannot be loaded', async () => {
    const server = installServer({ failGet: true });
    render(<AdminMultiAccountSettingsSection />);

    expect(await screen.findByText('Could not load the multi-account setting.')).toBeInTheDocument();
    server.failGet = false;
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('switch', { name: 'Allow multiple accounts per browser' })).not.toBeChecked();
  });
});
