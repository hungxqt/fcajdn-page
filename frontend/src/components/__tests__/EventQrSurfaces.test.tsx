import type { Ref } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminEventFeedbackQrCard } from '../feedback/AdminEventFeedbackQrCard';
import { AdminEventPollPresenterPage } from '../../pages/admin/AdminEventPollPresenterPage';

vi.mock('qrcode.react', () => ({
  QRCodeSVG: ({ value, ref, 'aria-label': label }: {
    value: string;
    ref?: Ref<SVGSVGElement>;
    'aria-label': string;
  }) => <svg ref={ref} role="img" aria-label={label} data-qr-value={value} viewBox="0 0 37 37" />,
}));

vi.mock('../../context/AuthContext', () => ({ useAuth: () => ({ isAdmin: true }) }));

vi.mock('../../lib/polling', () => ({
  useConditionalPoll: () => ({
    data: {
      event_title: 'Cloud Workshop',
      polls: [
        { id: 'poll-1', status: 'open', question: 'First poll', options: [], participation_rate_pct: 0 },
        { id: 'poll-2', status: 'closed', question: 'Second poll', options: [], participation_rate_pct: 0 },
      ],
    },
    loading: false,
  }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it('exports a standalone feedback QR and reports clipboard success or failure', async () => {
  const url = `${window.location.origin}/events/ev%20one#feedback`;
  const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error('denied'));
  vi.stubGlobal('navigator', { clipboard: { writeText } });
  const exported = { href: '', filename: '' };
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
    exported.href = this.href;
    exported.filename = this.download;
  });

  render(<MemoryRouter><AdminEventFeedbackQrCard eventId="ev one" /></MemoryRouter>);
  expect(screen.getByRole('img', { name: 'Event feedback QR code' })).toHaveAttribute('data-qr-value', url);
  expect(screen.getByRole('link', { name: url })).toHaveAttribute('href', '/events/ev%20one#feedback');
  expect(screen.getByRole('link', { name: 'Open presenter' })).toHaveAttribute('href', '/admin/events/ev%20one/feedback/present');

  const copy = screen.getByRole('button', { name: 'Copy link' });
  fireEvent.click(copy);
  await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('Feedback link copied.'));
  expect(writeText).toHaveBeenCalledWith(url);
  fireEvent.click(copy);
  await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('Could not copy the link.'));

  fireEvent.click(screen.getByRole('button', { name: 'Download SVG' }));
  expect(exported.filename).toBe('event-ev%20one-feedback-qr.svg');
  const markup = decodeURIComponent(exported.href.split(',')[1]);
  const document = new DOMParser().parseFromString(markup, 'image/svg+xml');
  expect(document.documentElement.namespaceURI).toBe('http://www.w3.org/2000/svg');
  expect(document.documentElement.getAttribute('width')).toBe('1024');
  expect(document.documentElement.getAttribute('viewBox')).toBe('0 0 37 37');
  expect(document.documentElement.getAttribute('data-qr-value')).toBe(url);
});

it('switches poll QR destinations in both directions and keeps the selected poll', async () => {
  const url = `${window.location.origin}/events/ev-one`;
  render(
    <MemoryRouter initialEntries={['/admin/events/ev-one/live-polls/present']}>
      <Routes>
        <Route path="/admin/events/:eventId/live-polls/present" element={<AdminEventPollPresenterPage />} />
      </Routes>
    </MemoryRouter>,
  );

  const options = within(screen.getByRole('group', { name: 'QR destination' }));
  const poll = options.getByRole('button', { name: 'Poll' });
  const feedback = options.getByRole('button', { name: 'Feedback' });
  expect(poll).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByRole('img', { name: 'Live poll QR code' })).toHaveAttribute('data-qr-value', url);

  fireEvent.click(screen.getByRole('button', { name: 'Next poll' }));
  expect(await screen.findByRole('heading', { name: 'Second poll' })).toBeInTheDocument();
  fireEvent.click(feedback);
  expect(feedback).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByText('Scan to share feedback')).toBeInTheDocument();
  expect(screen.getByRole('img', { name: 'Event feedback QR code' })).toHaveAttribute('data-qr-value', `${url}#feedback`);

  fireEvent.click(poll);
  expect(poll).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByRole('img', { name: 'Live poll QR code' })).toHaveAttribute('data-qr-value', url);
  expect(screen.getByRole('heading', { name: 'Second poll' })).toBeInTheDocument();
});
