import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApplyToSpeakPage } from './ApplyToSpeakPage';
import { ApiError, apiFetch } from '../../lib/api';
import { saveRegistrationDraft } from '../../lib/registrationDraft';
import type { IntakeQuestionView } from '../../types/api';

const auth = vi.hoisted(() => ({
  user: { id: 'u1', profile: { complete: true, missing_fields: [] as string[] } },
  refreshUser: vi.fn(),
}));
vi.mock('../../context/AuthContext', () => ({ useAuth: () => auth }));
vi.mock('../../lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../lib/api')>()),
  apiFetch: vi.fn(),
}));

const event = {
  id: 'e1',
  title: 'Rust Meetup',
  status: 'published',
  speaker_application_window: { is_open: true, closes_at: '2099-01-01T00:00:00Z' },
  registration_window: { is_open: true },
  intake_questions: [
    { id: 'laptop', label: 'I will bring a laptop', field_type: 'boolean', options: [], is_required: true, display_order: 0, help_text: null },
  ] satisfies IntakeQuestionView[],
};
const applyPath = '/events/e1/apply';

function renderPage() {
  const router = createMemoryRouter([
    { path: applyPath.replace('e1', ':eventId'), element: <ApplyToSpeakPage /> },
    { path: '/settings/notifications', element: <h1>Applicant profile</h1> },
    { path: '/me/profile', element: <h1>Applicant profile</h1> },
    { path: '/me/submissions/:id', element: <h1>Proposal received</h1> },
  ], { initialEntries: [applyPath] });
  return { ...render(<RouterProvider router={router} />), router };
}

describe('ApplyToSpeakPage', () => {
  beforeEach(() => {
    localStorage.clear();
    sessionStorage.clear();
    auth.user.profile = { complete: true, missing_fields: [] };
    vi.mocked(apiFetch).mockReset().mockResolvedValue(event);
    vi.stubGlobal('scrollTo', vi.fn());
  });

  afterEach(() => vi.restoreAllMocks());

  it('validates attendee fields before review and submits what each role shows', async () => {
    const user = userEvent.setup();
    vi.mocked(apiFetch).mockResolvedValueOnce(event).mockResolvedValueOnce({ id: 's1' });
    renderPage();
    await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('checkbox', { name: /Also apply to attend/ }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const reason = screen.getByLabelText(/Reason for attending/);
    expect(reason).toHaveFocus();
    await user.type(reason, 'To learn about Rust ownership.');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const laptop = screen.getByRole('checkbox', { name: /I will bring a laptop/ });
    expect(laptop).toHaveFocus();
    await user.click(laptop);
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(screen.getByText('Safer Rust')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Attendee application' })).toBeInTheDocument();
    expect(screen.getByText('To learn about Rust ownership.')).toBeInTheDocument();
    expect(screen.getByText('I will bring a laptop')).toBeInTheDocument();
    await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
    await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
    expect(apiFetch).toHaveBeenLastCalledWith('/api/v1/events/e1/speaker-submissions', {
      method: 'POST',
      body: expect.objectContaining({
        apply_as_attendee: true,
        attendee_reason: 'To learn about Rust ownership.',
        attendee_answers: [{ question_id: 'laptop', value: true }],
      }),
    });
    expect(await screen.findByRole('heading', { name: 'Proposal received' })).toBeInTheDocument();
  });

  it('returns to the attendee fields when the server rejects an answer', async () => {
    const user = userEvent.setup();
    vi.mocked(apiFetch).mockResolvedValueOnce(event).mockRejectedValueOnce(new ApiError({
      status: 422, code: 'validation_failed', description: 'Invalid attendee answer.',
      errors: { 'attendee_answers.laptop': [{ code: 'prerequisite_required' }] },
    }));
    renderPage();
    await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('checkbox', { name: /Also apply to attend/ }));
    await user.type(screen.getByLabelText(/Reason for attending/), 'To learn about Rust ownership.');
    await user.click(screen.getByRole('checkbox', { name: /I will bring a laptop/ }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
    await user.click(screen.getByRole('button', { name: 'Submit a talk' }));

    const confirmation = await screen.findByRole('checkbox', { name: /I will bring a laptop/ });
    expect(confirmation).toHaveAccessibleDescription('Please confirm: I will bring a laptop');
    expect(screen.getByLabelText(/Reason for attending/)).toHaveValue('To learn about Rust ownership.');
  });

  it('links to the existing attendee application from its effective status', async () => {
    const user = userEvent.setup();
    vi.mocked(apiFetch).mockResolvedValue({
      ...event,
      registration_window: { is_open: false },
      viewer: { attendee_participation: { type: 'attendee', status: 'pending', effective_status: 'application_expired', registration_id: 'r1' } },
    });
    renderPage();
    await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(screen.getByText('Application expired', { exact: false })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'View my application' })).toHaveAttribute('href', '/me/events/e1');
    expect(screen.queryByRole('checkbox', { name: /Also apply to attend/ })).not.toBeInTheDocument();
  });

  it('shows missing profile fields before editing and resumes a saved review without restoring consent', async () => {
    const user = userEvent.setup();
    auth.user.profile = { complete: false, missing_fields: ['job_title'] };
    const { router } = renderPage();
    expect(await screen.findByText('Job title')).toBeInTheDocument();
    await user.type(screen.getByLabelText(/Topic title/), 'Safer Rust');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.type(screen.getByLabelText(/Notes to organizers/), 'Notes saved before leaving.');
    await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
    expect(screen.getByRole('button', { name: 'Submit a talk' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Update application profile' }));
    expect(await screen.findByRole('heading', { name: 'Applicant profile' })).toBeInTheDocument();

    auth.user.profile = { complete: true, missing_fields: [] };
    await act(() => router.navigate(applyPath));
    expect(await screen.findByRole('heading', { name: 'Confirm' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Notes to organizers/)).toHaveValue('Notes saved before leaving.');
    expect(screen.getByRole('checkbox', { name: /I confirm/ })).not.toBeChecked();
    expect(apiFetch).toHaveBeenCalledTimes(2);
  });

  it('offers a new attendee application after rejection', async () => {
    const user = userEvent.setup();
    vi.mocked(apiFetch).mockResolvedValue({
      ...event,
      viewer: { attendee_participation: { type: 'attendee', status: 'rejected', effective_status: 'rejected' } },
    });
    renderPage();
    await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('checkbox', { name: /Also apply to attend/ }));
    expect(screen.getByLabelText(/Reason for attending/)).toBeRequired();
  });

  it('keeps a restricted user out of the application', async () => {
    vi.mocked(apiFetch).mockResolvedValue({
      ...event,
      viewer: { self_service_restricted: true, attendee_participation: { status: 'rejected' } },
    });
    renderPage();
    expect(await screen.findByText('Self-service applications are blocked for this event')).toBeInTheDocument();
    expect(screen.queryByLabelText(/Topic title/)).not.toBeInTheDocument();
  });

  it.each(['required question added', 'answered question removed', 'question reload needs retry'])(
    'reloads changed intake and preserves valid answers (%s)',
    async (change) => {
      const user = userEvent.setup();
      const removed = { ...event.intake_questions[0], id: 'old', label: 'Old question', is_required: false, display_order: 1 };
      const added = { ...event.intake_questions[0], id: 'new', label: 'New required question', display_order: 2 };
      const needsRetry = change === 'question reload needs retry';
      const addedQuestion = change !== 'answered question removed';
      const original = { ...event, intake_questions: [...event.intake_questions, removed] };
      const refreshed = { ...event, intake_questions: addedQuestion ? [...original.intake_questions, added] : event.intake_questions };
      vi.mocked(apiFetch).mockResolvedValueOnce(original).mockRejectedValueOnce(new ApiError({
        status: 422,
        code: addedQuestion ? 'validation_failed' : 'invalid_intake_questions',
        description: 'The questions changed.',
        errors: addedQuestion ? { 'attendee_answers.new': [{ code: 'required' }] } : { question_ids: ['old'] },
      }));
      if (needsRetry) vi.mocked(apiFetch).mockRejectedValueOnce(new Error('Offline'));
      vi.mocked(apiFetch).mockResolvedValueOnce(refreshed).mockResolvedValueOnce({ id: 's1' });
      renderPage();
      await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
      await user.click(screen.getByRole('button', { name: 'Continue' }));
      await user.click(screen.getByRole('checkbox', { name: /Also apply to attend/ }));
      await user.type(screen.getByLabelText(/Reason for attending/), 'Learn Rust ownership.');
      await user.click(screen.getByRole('checkbox', { name: /I will bring a laptop/ }));
      await user.click(screen.getByRole('checkbox', { name: /Old question/ }));
      await user.click(screen.getByRole('button', { name: 'Continue' }));
      await user.type(screen.getByLabelText(/Notes to organizers/), 'Keep my notes.');
      await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
      await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
      const heading = await screen.findByRole('heading', { name: 'Speaker profile' });
      if (needsRetry) {
        expect(screen.getByRole('button', { name: 'Continue' })).toBeDisabled();
        await user.click(screen.getByRole('button', { name: 'Reload registration questions' }));
      }
      expect(vi.mocked(apiFetch).mock.calls.map(([path]) => path)).toEqual([
        '/api/v1/events/e1', '/api/v1/events/e1/speaker-submissions', '/api/v1/events/e1',
        ...(needsRetry ? ['/api/v1/events/e1'] : []),
      ]);
      expect(screen.getByLabelText(/Reason for attending/)).toHaveValue('Learn Rust ownership.');
      expect(screen.getByRole('checkbox', { name: /I will bring a laptop/ })).toBeChecked();
      if (addedQuestion) {
        const question = await screen.findByRole('checkbox', { name: /New required question/ });
        await waitFor(() => expect(question).toHaveFocus());
        await user.click(question);
      } else {
        await waitFor(() => expect(heading).toHaveFocus());
        expect(screen.queryByRole('checkbox', { name: /Old question/ })).not.toBeInTheDocument();
      }
      await user.click(screen.getByRole('button', { name: 'Continue' }));
      expect(screen.getByLabelText(/Notes to organizers/)).toHaveValue('Keep my notes.');
      expect(screen.getByRole('checkbox', { name: /I confirm/ })).not.toBeChecked();
      await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
      await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
      expect(apiFetch).toHaveBeenLastCalledWith('/api/v1/events/e1/speaker-submissions', {
        method: 'POST',
        body: expect.objectContaining({
          attendee_reason: 'Learn Rust ownership.',
          attendee_answers: addedQuestion ? [
            { question_id: 'laptop', value: true }, { question_id: 'old', value: true }, { question_id: 'new', value: true },
          ] : [{ question_id: 'laptop', value: true }],
        }),
      });
      expect(await screen.findByRole('heading', { name: 'Proposal received' })).toBeInTheDocument();
    },
  );

  it('guards navigation and can copy the whole draft when only session storage fails', async () => {
    const setItem = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(function (this: Storage, key, value) {
      if (this === sessionStorage) throw new DOMException('Storage full', 'QuotaExceededError');
      setItem.call(this, key, value);
    });
    auth.user.profile = { complete: false, missing_fields: ['job_title'] };
    const user = userEvent.setup();
    renderPage();
    await user.type(await screen.findByLabelText(/Topic title/), 'Safer Rust');
    await user.type(screen.getByLabelText(/Estimated duration/), '25');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('checkbox', { name: /Also apply to attend/ }));
    await user.type(screen.getByLabelText(/Reason for attending/), 'Learn Rust ownership.');
    await user.click(screen.getByRole('checkbox', { name: /I will bring a laptop/ }));
    await user.click(screen.getByRole('button', { name: 'Update application profile' }));
    expect(localStorage.getItem('fcaj:speaker-draft:e1:u1')).toContain('Safer Rust');
    expect(await screen.findByText(/could not save .*draft/i)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Stay on page' }));
    expect(screen.getByLabelText(/Reason for attending/)).toHaveValue('Learn Rust ownership.');
    await user.click(screen.getByRole('button', { name: 'Copy draft' }));
    const copied = await navigator.clipboard.readText();
    for (const content of ['Safer Rust', '25', 'Learn Rust ownership.', 'I will bring a laptop', 'Yes']) {
      expect(copied).toContain(content);
    }
  });

  it('requires an explicit speaker-only choice if attendee registration closed before draft restore', async () => {
    localStorage.setItem('fcaj:speaker-draft:e1:u1', JSON.stringify({
      step: 3, topic_title: 'Safer Rust', speaker_bio: 'I teach Rust.', apply_as_attendee: true,
      notes_to_admin: 'Keep my notes.',
    }));
    saveRegistrationDraft('u1', 'e1:speaker', { reason: 'Learn Rust ownership.', answers: { laptop: true } });
    const closed = { ...event, registration_window: { is_open: false, closes_at: '2000-01-01T00:00:00Z' } };
    vi.mocked(apiFetch).mockResolvedValueOnce(closed).mockResolvedValueOnce({ id: 's1' });
    const user = userEvent.setup();
    renderPage();
    expect(await screen.findByText(/attendee registration has closed/i)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Speaker profile' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Speaker bio/)).toHaveValue('I teach Rust.');
    expect(screen.queryByRole('button', { name: 'Submit a talk' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy draft' }));
    expect(await navigator.clipboard.readText()).toContain('Learn Rust ownership.');
    await user.click(screen.getByRole('button', { name: 'Continue with speaker proposal only' }));
    expect(screen.getByRole('heading', { name: 'Confirm' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Notes to organizers/)).toHaveValue('Keep my notes.');
    expect(screen.queryByRole('heading', { name: 'Attendee application' })).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: /I confirm/ })).not.toBeChecked();
    await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
    expect(apiFetch).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
    await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
    const submission = vi.mocked(apiFetch).mock.calls[1]?.[1]?.body;
    expect(submission).toMatchObject({ topic_title: 'Safer Rust', apply_as_attendee: false });
    expect(submission).not.toHaveProperty('attendee_reason');
    expect(submission).not.toHaveProperty('attendee_answers');
    expect(await screen.findByRole('heading', { name: 'Proposal received' })).toBeInTheDocument();
  });

  it.each(['application_limit_reached', 'event_not_open_for_registration'])(
    'returns to step two when submitting both roles returns %s',
    async (code) => {
      localStorage.setItem('fcaj:speaker-draft:e1:u1', JSON.stringify({
        step: 3, topic_title: 'Safer Rust', apply_as_attendee: true,
      }));
      saveRegistrationDraft('u1', 'e1:speaker', { reason: 'Learn Rust ownership.', answers: { laptop: true } });
      vi.mocked(apiFetch).mockResolvedValueOnce(event)
        .mockRejectedValueOnce(new ApiError({ status: 409, code, description: code }))
        .mockResolvedValueOnce({ id: 's1' });
      const user = userEvent.setup();
      renderPage();
      await user.click(await screen.findByRole('checkbox', { name: /I confirm/ }));
      await user.click(screen.getByRole('button', { name: 'Submit a talk' }));

      await screen.findByRole('heading', { name: 'Speaker profile' });
      if (code === 'application_limit_reached') {
        expect(screen.getByText(/reached the attendee application limit/i)).toBeInTheDocument();
        const option = screen.getByRole('checkbox', { name: /Also apply to attend/ });
        await waitFor(() => expect(option).toHaveFocus());
        expect(screen.getByLabelText(/Reason for attending/)).toHaveValue('Learn Rust ownership.');
        await user.click(option);
        await user.click(screen.getByRole('button', { name: 'Continue' }));
      } else {
        expect(screen.getByText(/attendee registration has closed/i)).toBeInTheDocument();
        await user.click(screen.getByRole('button', { name: 'Continue with speaker proposal only' }));
      }
      expect(screen.getByRole('checkbox', { name: /I confirm/ })).not.toBeChecked();
      await user.click(screen.getByRole('checkbox', { name: /I confirm/ }));
      await user.click(screen.getByRole('button', { name: 'Submit a talk' }));
      expect(vi.mocked(apiFetch).mock.calls[2]?.[1]?.body).toMatchObject({ apply_as_attendee: false });
      expect(await screen.findByRole('heading', { name: 'Proposal received' })).toBeInTheDocument();
    },
  );

  it('resumes at step two when the saved attendee answers no longer satisfy the active questions', async () => {
    localStorage.setItem('fcaj:speaker-draft:e1:u1', JSON.stringify({
      step: 3, topic_title: 'Safer Rust', apply_as_attendee: true,
    }));
    renderPage();
    expect(await screen.findByRole('heading', { name: 'Speaker profile' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Reason for attending/)).toBeInTheDocument();
  });
});
