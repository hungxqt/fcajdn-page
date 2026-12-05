import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventLabChecklistView } from '../../types/api';
import { AttendeeLabChecklistCard } from './AttendeeLabChecklistCard';

beforeEach(() => {
  setCsrfToken('csrf-att');
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

function makeChecklist(overrides: Partial<EventLabChecklistView> = {}): EventLabChecklistView {
  return {
    event_id: 'ev-1',
    can_track_progress: true,
    total_items: 2,
    required_items: 1,
    total_estimated_minutes: 25,
    my_completed_items: 0,
    my_completed_required_items: 0,
    my_ready: false,
    items: [
      {
        id: 'item-1',
        title: 'Install AWS CLI v2',
        description: 'Run `aws --version` <script>alert(1)</script>',
        category: 'cli_tools',
        resource_url: 'https://docs.aws.amazon.com/cli',
        resource_label: 'Install guide',
        estimated_minutes: 15,
        is_required: true,
        display_order: 0,
        completed: false,
        completed_at: null,
      },
      {
        id: 'item-2',
        title: 'Fork workshop starter',
        description: null,
        category: 'repository',
        resource_url: null,
        resource_label: null,
        estimated_minutes: 10,
        is_required: false,
        display_order: 1,
        completed: false,
        completed_at: null,
      },
    ],
    ...overrides,
  };
}

describe('AttendeeLabChecklistCard', () => {
  it('hides cleanly when event has zero active lab checklist items', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      Response.json(makeChecklist({ total_items: 0, required_items: 0, items: [] })),
    );

    const { container } = render(
      <AttendeeLabChecklistCard eventId="ev-1" eventStatus="published" />,
    );

    await waitFor(() => expect(globalThis.fetch).toHaveBeenCalledTimes(1));
    expect(container.querySelector('#lab-checklist')).toBeNull();
  });

  it('toggles progress optimistically, updates <progress>, announces completion, and sanitizes markdown with zero inline styles', async () => {
    const initial = makeChecklist();
    const updated = makeChecklist({
      my_completed_items: 1,
      my_completed_required_items: 1,
      my_ready: true,
      items: [
        { ...initial.items[0], completed: true, completed_at: '2026-12-01T00:00:00Z' },
        initial.items[1],
      ],
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'PUT') return Response.json(updated);
      return Response.json(initial);
    });

    const { container } = render(
      <AttendeeLabChecklistCard eventId="ev-1" eventStatus="published" />,
    );

    expect(await screen.findByText('Install AWS CLI v2')).toBeInTheDocument();
    expect(container.querySelectorAll('[style]')).toHaveLength(0);
    expect(container.querySelector('script')).toBeNull();

    const progress = container.querySelector('progress');
    expect(progress).not.toBeNull();
    expect(progress?.value).toBe(0);
    expect(progress?.max).toBe(1);

    const link = screen.getByRole('link', { name: 'Install guide' });
    expect(link).toHaveAttribute('href', 'https://docs.aws.amazon.com/cli');
    expect(link).toHaveAttribute('rel', 'noopener noreferrer');

    const checkbox = screen.getByRole('checkbox', { name: /Install AWS CLI v2/ });
    fireEvent.click(checkbox);

    await waitFor(() =>
      expect(screen.getByText('All required setup complete!')).toBeInTheDocument(),
    );
    expect(progress?.value).toBe(1);
    expect(screen.getByRole('status')).toHaveTextContent(
      /All required workshop setup steps are complete/i,
    );
  });

  it('rolls back optimistic toggle and surfaces error banner when API request fails', async () => {
    const initial = makeChecklist();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (init?.method === 'PUT') {
        return Response.json(
          { error: 'lab_checklist_locked', description: 'Locked' },
          { status: 409 },
        );
      }
      return Response.json(initial);
    });

    render(<AttendeeLabChecklistCard eventId="ev-1" eventStatus="published" />);

    const checkbox = await screen.findByRole('checkbox', { name: /Install AWS CLI v2/ });
    expect(checkbox).toHaveAttribute('aria-checked', 'false');

    fireEvent.click(checkbox);

    expect(await screen.findByRole('alert')).toHaveTextContent(/completed or been cancelled/i);
    expect(screen.getByRole('checkbox', { name: /Install AWS CLI v2/ })).toHaveAttribute(
      'aria-checked',
      'false',
    );
  });

  it('renders checkboxes disabled when event is completed', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      Response.json(makeChecklist({ can_track_progress: false })),
    );

    render(<AttendeeLabChecklistCard eventId="ev-1" eventStatus="completed" />);

    const checkbox = await screen.findByRole('checkbox', { name: /Install AWS CLI v2/ });
    expect(checkbox).toBeDisabled();
    expect(screen.getByText(/read-only/i)).toBeInTheDocument();
  });
});
