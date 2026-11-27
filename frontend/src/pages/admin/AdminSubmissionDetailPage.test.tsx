import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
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
  admin_share_slides_approved: false, slides_shared_publicly: false, recording_url: null, repo_url: null,
  resources_locked_by_admin: false, submitted_at: submittedAt, updated_at: submittedAt,
};

function renderSubmission(value: AdminSpeakerSubmissionView) {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
    String(input).endsWith('/api/v1/admin/speaker-submissions/sub-1')
      ? new Response(JSON.stringify(value), { headers: { 'Content-Type': 'application/json' } })
      : new Response('{}', { status: 404 }),
  );
  render(
    <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
      <Routes><Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} /></Routes>
    </MemoryRouter>,
  );
}

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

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
