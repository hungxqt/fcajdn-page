import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminSpeakerSubmissionView } from '../../types/api';
import { AdminSubmissionDetailPage } from './AdminSubmissionDetailPage';

const submittedAt = '2026-10-01T00:00:00Z';
const bio = 'I help teams build reliable cloud infrastructure.';
const submission: AdminSpeakerSubmissionView = {
  id: 'sub-1',
  event: {
    id: 'ev-1', title: 'Cloud day', status: 'published',
    starts_at: '2026-10-11T00:00:00Z', ends_at: '2026-10-12T00:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
  },
  applicant: {
    id: 'u1', name: 'Tran Minh', email: 'minh@example.test', headline: null,
    bio, github_url: null, linkedin_url: null, website_url: null,
  },
  topic_title: 'Cloud infrastructure', topic_description: null, speaker_bio: bio, tags: ['Cloud'],
  estimated_duration_minutes: null, notes_to_admin: null, status: 'approved', effective_status: 'approved',
  reviewed_by: null, reviewed_at: null, review_note: null, reviewed_from_status: null,
  approved_by: null, approved_at: null, approval_note: null, has_checked_in: false,
  review: {
    can_approve: false, can_request_changes: false, can_reject: false, can_revoke: false,
    approve_blocked_reason: 'started', request_changes_blocked_reason: 'started',
    reject_blocked_reason: 'started', revoke_blocked_reason: 'started',
  },
  active_restriction: null, private_notes: null, file: null, session_starts_at: null,
  session_ends_at: null, session_room: null, display_order: 0, speaker_share_slides: false,
  admin_share_slides_approved: false, speaker_allow_public_slides: false,
  admin_public_slides_approved: false, slides_shared_publicly: false, recording_url: null, repo_url: null,
  resources_locked_by_admin: false, submitted_at: submittedAt, updated_at: submittedAt,
};

function renderSubmission(value: AdminSpeakerSubmissionView) {
  const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = String(input);
    if (url.endsWith('/api/v1/admin/speaker-submissions/sub-1')) return Response.json(value);
    if (url.endsWith('/sub-1/schedule') && init?.method === 'PATCH') {
      return Response.json({ ...value, ...JSON.parse(String(init.body)) });
    }
    if (url.endsWith('/files/file-1/download-url')) {
      return Response.json({ download_url: 'https://example.test/slides.pdf' });
    }
    return new Response('{}', { status: 404 });
  });
  render(
    <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
      <Routes><Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} /></Routes>
    </MemoryRouter>,
  );
  return fetchMock;
}

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

it.each([
  { eventStatus: 'published', reason: 'started', message: 'The event has started. Reject and revoke are locked.' },
  { eventStatus: 'completed', reason: 'event_not_open', message: 'The event has ended. Reject and revoke are locked.' },
] as const)('shows applicant and bio once and summarizes locked moderation for a $eventStatus event', async ({ eventStatus, reason, message }) => {
  renderSubmission({
    ...submission,
    event: { ...submission.event, status: eventStatus },
    review: { ...submission.review, reject_blocked_reason: reason, revoke_blocked_reason: reason },
  });

  expect(await screen.findByRole('heading', { name: submission.topic_title })).toBeInTheDocument();
  expect(screen.getAllByText(submission.applicant.email)).toHaveLength(1);
  expect(screen.getByRole('link', { name: submission.event.title })).toHaveAttribute('href', '/admin/events/ev-1');
  expect(screen.getAllByText(bio)).toHaveLength(1);
  expect(screen.getByText(/Submitted at/)).toBeInTheDocument();
  expect(screen.getByText(message)).toBeInTheDocument();
  expect(screen.queryByRole('heading', { name: 'Reject approved proposal' })).toBeNull();
  expect(screen.queryByRole('heading', { name: 'Revoke talk' })).toBeNull();
});

it('keeps a distinct profile bio and the actions an admin can take', async () => {
  renderSubmission({
    ...submission,
    applicant: { ...submission.applicant, bio: 'I organize meetups in Da Nang.' },
    event: { ...submission.event, starts_at: '2099-01-01T00:00:00Z', ends_at: '2099-01-02T00:00:00Z' },
    review: { ...submission.review, can_reject: true, can_revoke: true, reject_blocked_reason: null, revoke_blocked_reason: null },
  });

  expect(await screen.findByText('Default speaker profile bio')).toBeInTheDocument();
  expect(screen.getByText('I organize meetups in Da Nang.')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Reject approved proposal' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Revoke talk' })).toBeEnabled();
});

it('puts editable resources near the title and shows the saved schedule and slide sharing for completed events', async () => {
  setCsrfToken('a.fixture');
  const fetchMock = renderSubmission({
    ...submission,
    event: { ...submission.event, status: 'completed' },
    session_starts_at: '2026-10-11T02:00:00Z',
    session_ends_at: '2026-10-11T03:30:00Z',
    session_room: 'Hall A',
    speaker_share_slides: true,
    admin_share_slides_approved: true,
    speaker_allow_public_slides: false,
    admin_public_slides_approved: false,
    slides_shared_publicly: true,
    recording_url: 'https://example.test/recording',
    repo_url: 'https://example.test/repo',
    resources_locked_by_admin: true,
    file: {
      id: 'file-1', original_filename: 'cloud-slides.pdf', status: 'active',
      file_kind: 'pdf', content_type: 'application/pdf', size_bytes: 1024, completed_at: null,
    },
  });

  const materials = await screen.findByRole('region', { name: 'Attached presentation slides' });
  const recording = screen.getByRole('textbox', { name: /Recording URL/ });
  expect(recording.compareDocumentPosition(materials) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(recording).toBeEnabled();
  expect(recording).toHaveValue('https://example.test/recording');
  expect(screen.getByRole('textbox', { name: /Repository \/ companion URL/ })).toHaveValue('https://example.test/repo');
  expect(screen.getByRole('checkbox', { name: /Lock speaker/ })).toBeChecked();
  expect(screen.getByRole('button', { name: 'Save talk resources' })).toBeEnabled();

  expect(screen.getByText('10/11/2026, 09:00 AM – 10:30 AM, Hall A', { exact: false })).toBeInTheDocument();
  expect(screen.queryByLabelText('Session start time')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Revoke sharing approval' })).not.toBeInTheDocument();
  expect(within(materials).getByText('Speaker agreed to share slides')).toBeInTheDocument();
  expect(within(materials).getByText('File sharing approved')).toBeInTheDocument();
  expect(within(materials).getByText('Available to confirmed attendees')).toBeInTheDocument();

  fireEvent.change(recording, { target: { value: 'https://example.test/new-recording' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save talk resources' }));
  expect(await screen.findByText('Talk recording and repository links updated.')).toBeInTheDocument();
  const patch = fetchMock.mock.calls.find(([url]) => String(url).endsWith('/sub-1/schedule'));
  expect(JSON.parse(String(patch?.[1]?.body))).toEqual({
    recording_url: 'https://example.test/new-recording',
    repo_url: 'https://example.test/repo',
    resources_locked_by_admin: true,
  });
  expect(screen.getByText('10/11/2026, 09:00 AM – 10:30 AM, Hall A', { exact: false })).toBeInTheDocument();
  expect(within(materials).getByText('Available to confirmed attendees')).toBeInTheDocument();

  vi.spyOn(window, 'open').mockImplementation(() => null);
  fireEvent.click(within(materials).getByRole('button', { name: 'Download slides' }));
  expect(await within(materials).findByRole('link', { name: 'Open direct download link' })).toHaveAttribute('href', 'https://example.test/slides.pdf');
  expect(fetchMock).toHaveBeenCalledWith(expect.stringContaining('/download-url'), expect.anything());
});

it('shows an unscheduled completed proposal without giving permission to share or download slides', async () => {
  renderSubmission({ ...submission, event: { ...submission.event, status: 'completed' } });

  expect(await screen.findByText('Not scheduled')).toBeInTheDocument();
  expect(screen.getByText('Speaker has not enabled slide sharing')).toBeInTheDocument();
  expect(screen.getByText('File sharing not approved')).toBeInTheDocument();
  expect(screen.getByText('Unavailable to confirmed attendees')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Approve slide sharing' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Download slides' })).not.toBeInTheDocument();
});

it('keeps the schedule and slide sharing controls for published events', async () => {
  renderSubmission(submission);

  expect(await screen.findByLabelText('Session start time')).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Save session schedule' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Approve slide sharing' })).toBeDisabled();
});

it('allows toggling Community Resource Library public slide approval when attendee sharing is approved', async () => {
  setCsrfToken('a.public.slides');
  const fetchMock = renderSubmission({
    ...submission,
    event: { ...submission.event, status: 'completed' },
    speaker_share_slides: true,
    admin_share_slides_approved: true,
    speaker_allow_public_slides: true,
    admin_public_slides_approved: false,
    slides_shared_publicly: true,
    file: {
      id: 'file-1',
      original_filename: 'slides.pdf',
      status: 'active',
      file_kind: 'pdf',
      content_type: 'application/pdf',
      size_bytes: 1024,
      completed_at: null,
    },
  });

  const checkbox = await screen.findByRole('checkbox', {
    name: /Also allow public post-event download in Community Resource Library/i,
  });
  expect(checkbox).toBeEnabled();
  expect(checkbox).not.toBeChecked();

  fireEvent.click(checkbox);
  expect(
    await screen.findByText(/Public Resource Library slide sharing approved/i),
  ).toBeInTheDocument();
  const patch = fetchMock.mock.calls.find(([url]) => String(url).endsWith('/sub-1/schedule'));
  expect(JSON.parse(String(patch?.[1]?.body))).toEqual({
    admin_public_slides_approved: true,
  });
});
