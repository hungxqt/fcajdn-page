import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { CalendarSubscribeDialog } from '../calendar/CalendarSubscribeDialog';

describe('CalendarSubscribeDialog (P4-F07)', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('opens native dialog with Apple/Google/Outlook subscribe links, updates ?alarm= query, and copies safely without disabling Copy button', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    const { container } = render(
      <CalendarSubscribeDialog
        open={true}
        onClose={() => {}}
        title="Subscribe to Rust Meetup"
        calendarName="FCAJ Rust"
        feedUrl="https://events.fcaj.test/api/v1/events/feed.ics?series=rust"
        allowAlarmQuery={true}
      />,
    );

    const dialog = container.querySelector('dialog');
    expect(dialog).not.toBeNull();
    expect(dialog).toHaveAttribute('open');
    expect(container.querySelector('[style]')).toBeNull();

    const appleLink = screen.getByRole('link', { name: /Apple Calendar/i });
    const googleLink = screen.getByRole('link', { name: /Google Calendar/i });
    const outlookLink = screen.getByRole('link', { name: /Outlook Web/i });

    expect(appleLink).toHaveAttribute(
      'href',
      'webcal://events.fcaj.test/api/v1/events/feed.ics?series=rust',
    );
    expect(googleLink).toHaveAttribute(
      'href',
      `https://calendar.google.com/calendar/r?cid=${encodeURIComponent('webcal://events.fcaj.test/api/v1/events/feed.ics?series=rust')}`,
    );
    expect(outlookLink.getAttribute('href')).toContain('outlook.live.com/calendar/0/addfromweb');

    // Selecting 30 minutes before updates ?alarm=30 across links and input URL.
    const select = screen.getByLabelText(/Event reminder alert/i);
    fireEvent.change(select, { target: { value: '30' } });

    expect(appleLink).toHaveAttribute(
      'href',
      'webcal://events.fcaj.test/api/v1/events/feed.ics?series=rust&alarm=30',
    );
    expect(screen.getByLabelText(/Subscription URL/i)).toHaveValue(
      'https://events.fcaj.test/api/v1/events/feed.ics?series=rust&alarm=30',
    );

    // Copy button remains enabled while live status updates outside the button.
    const copyBtn = screen.getByRole('button', { name: /Copy URL/i });
    fireEvent.click(copyBtn);
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        'https://events.fcaj.test/api/v1/events/feed.ics?series=rust&alarm=30',
      );
    });
    expect(copyBtn).not.toBeDisabled();
    expect(screen.getByRole('status')).toHaveTextContent('Copied feed URL.');
  });

  it('displays secret URL warning and hides ?alarm selector when isPrivateFeed is true', () => {
    const { container } = render(
      <CalendarSubscribeDialog
        open={true}
        onClose={() => {}}
        feedUrl="https://events.fcaj.test/api/v1/calendar/me/secret-token-123456.ics"
        isPrivateFeed={true}
        allowAlarmQuery={false}
      />,
    );

    expect(screen.getByText(/Keep this link secret/i)).toBeInTheDocument();
    expect(screen.queryByLabelText(/Event reminder alert/i)).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Apple Calendar/i })).toHaveAttribute(
      'href',
      'webcal://events.fcaj.test/api/v1/calendar/me/secret-token-123456.ics',
    );
    expect(container.querySelector('[style]')).toBeNull();
  });
});
