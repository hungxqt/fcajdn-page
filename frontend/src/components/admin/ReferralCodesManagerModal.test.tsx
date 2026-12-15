import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { ReferralCodesManagerModal, ReferralCodesManagerPanel } from './ReferralCodesManagerModal';

const title = 'Serverless Community Workshop in Central Vietnam with a Long Event Name';
const event = { id: 'event with & spaces', title };

function Example() {
  const [open, setOpen] = useState(false);
  return <>
    <button onClick={() => setOpen(true)}>Open link builder</button>
    <ReferralCodesManagerModal open={open} onClose={() => setOpen(false)} availableEvents={[event]} />
  </>;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  clearCsrfToken();
});

it('builds full encoded links and preserves input on copy errors and duplicate code errors', async () => {
  setCsrfToken('mock-csrf');
  const createRequests: unknown[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
    if (init?.method === 'POST') {
      createRequests.push(JSON.parse(String(init.body)));
      return Response.json({ error: 'referral_code_already_exists' }, { status: 409 });
    }
    return Response.json({ codes: [{
      id: 'ref-1', code: 'partner-1', label: 'Community', is_active: true,
      event_id: null, partner_category: 'ambassador', applied_count: 0, confirmed_count: 0, checked_in_count: 0,
    }], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 } });
  });
  const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error('denied'));
  const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
  try {
    render(<Example />);
    const trigger = screen.getByRole('button', { name: 'Open link builder' });
    trigger.focus();
    fireEvent.click(trigger);
    const dialog = await screen.findByRole('dialog');
    const form = within(dialog);
    const scope = form.getByLabelText('Scope');
    expect(scope).toHaveDisplayValue('Community-wide (all events)');
    const output = form.getByRole('textbox', { name: 'Generated shareable URL' });
    expect(output).toHaveAttribute('aria-readonly', 'true');
    expect(output).toHaveTextContent('/events');
    fireEvent.change(form.getByLabelText('utm_campaign'), { target: { value: 'Đà Nẵng & cloud' } });
    let url = new URL(output.textContent!);
    expect(url.searchParams.get('utm_campaign')).toBe('nngcloud');
    expect(url.searchParams.has('ref')).toBe(false);

    fireEvent.change(form.getByLabelText('Landing page'), { target: { value: event.id } });
    fireEvent.change(scope, { target: { value: event.id } });
    expect(scope).toHaveAccessibleDescription(title);
    const referral = await form.findByRole('option', { name: /partner-1/ });
    fireEvent.change(referral.parentElement!, { target: { value: 'partner-1' } });
    url = new URL(output.textContent!);
    expect(url.pathname).toBe('/events/event%20with%20%26%20spaces');
    expect(url.searchParams.get('ref')).toBe('partner-1');
    expect(url.searchParams.get('utm_campaign')).toBe('nngcloud');

    const copy = form.getByRole('button', { name: 'Copy share link' });
    fireEvent.click(copy);
    expect(await form.findByText('Share link copied')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith(url.href);
    fireEvent.click(copy);
    expect(await form.findByText(/Could not copy your share link/)).toBeInTheDocument();
    expect(form.getByLabelText('utm_campaign')).toHaveValue('Đà Nẵng & cloud');

    fireEvent.change(form.getByRole('textbox', { name: /^Referral code/ }), { target: { value: 'Partner-1' } });
    fireEvent.change(form.getByRole('textbox', { name: /^Partner or campaign label/ }), { target: { value: 'Second code' } });
    fireEvent.click(form.getByRole('button', { name: 'Create referral code' }));
    expect(await form.findByText(/another referral code in this scope/i)).toBeInTheDocument();
    expect(createRequests).toEqual([{
      code: 'partner-1', label: 'Second code', partner_category: 'ambassador', event_id: event.id,
    }]);
    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(trigger).toHaveFocus());
    expect(screen.queryByRole('dialog')).toBeNull();
  } finally {
    if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
    else Reflect.deleteProperty(navigator, 'clipboard');
  }
});

it('shows a fixed event name and path without allowing the scope to change', async () => {
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(Response.json({ codes: [] }));
  render(<ReferralCodesManagerPanel isGlobalAdmin={false} fixedEventId={event.id} fixedEventTitle={title} />);
  expect(await screen.findByText('No referral codes yet')).toBeInTheDocument();
  expect(screen.queryByRole('combobox', { name: 'Scope' })).toBeNull();
  expect(screen.getByText(new RegExp(title + ' ·'))).toHaveTextContent('/events/event%20with%20%26%20spaces');
});
