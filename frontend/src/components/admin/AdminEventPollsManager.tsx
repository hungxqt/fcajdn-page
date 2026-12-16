import {
  Archive,
  BarChart3,
  CheckCircle2,
  EyeOff,
  Lock,
  MonitorPlay,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Square,
  Users,
} from 'lucide-react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { LiveStatusBadge } from '../ui/LiveStatusBadge';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  archiveAdminEventPoll,
  closeAdminEventPoll,
  fetchAdminEventPolls,
  openAdminEventPoll,
  revealAdminQuizPoll,
} from '../../lib/livePollsApi';
import { useConditionalPoll } from '../../lib/polling';
import type { AdminEventPollView, AdminEventPollsOverviewView } from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { StatusPill } from '../ui/StatusPill';
import { AdminPollFormModal } from './AdminPollFormModal';
import { AdminPollVotersModal } from './AdminPollVotersModal';

export interface AdminEventPollsManagerProps {
  eventId: string;
}

function pollStatusTone(status: AdminEventPollView['status']) {
  switch (status) {
    case 'open':
      return 'success' as const;
    case 'closed':
      return 'info' as const;
    case 'archived':
      return 'neutral' as const;
    case 'draft':
    default:
      return 'warning' as const;
  }
}

export function AdminEventPollsManager({ eventId }: AdminEventPollsManagerProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editingPoll, setEditingPoll] = useState<AdminEventPollView | null>(null);
  const [votersPoll, setVotersPoll] = useState<AdminEventPollView | null>(null);
  const [confirmRevealPoll, setConfirmRevealPoll] = useState<AdminEventPollView | null>(null);
  const [confirmArchivePoll, setConfirmArchivePoll] = useState<AdminEventPollView | null>(null);
  const [busyPollId, setBusyPollId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);

  const fetcher = useCallback(
    ({ etag, signal }: { etag: string | null; signal: AbortSignal }) =>
      fetchAdminEventPolls(eventId, { etag, signal }),
    [eventId],
  );

  const getIntervalMs = useCallback(
    (snapshot: AdminEventPollsOverviewView | null) =>
      snapshot?.recommended_poll_interval_ms ?? 20_000,
    [],
  );

  const realtimeConfig = useMemo(
    () => ({
      module: 'realtime.live_qa' as const,
      topics: [`event:${eventId}:polls`],
      fallbackOnlyWhenRealtimeEnabled: false,
    }),
    [eventId],
  );

  const { data, loading, error, refresh } = useConditionalPoll<AdminEventPollsOverviewView>({
    enabled: Boolean(eventId),
    fetcher,
    getIntervalMs,
    jitterMs: 500,
    elementRef: containerRef,
    resetKey: eventId,
    realtime: realtimeConfig,
  });

  const handleLifecycle = async (
    poll: AdminEventPollView,
    action: () => Promise<AdminEventPollView>,
    successMsg: string,
  ) => {
    setBusyPollId(poll.id);
    setActionError(null);
    setStatusMessage(null);
    try {
      await action();
      setStatusMessage(successMsg);
      await refresh();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyPollId(null);
    }
  };

  const polls = (data?.polls ?? []).filter((p) => showArchived || p.status !== 'archived');
  const analytics = data?.analytics;

  return (
    <div ref={containerRef} data-slot="admin-event-polls-manager">
    <Card compact>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <div>
          <h2 className="section-title ui-m-0 flex items-center gap-2">
            <BarChart3 className="size-5" aria-hidden="true" />
            Live polls &amp; mini-quizzes
            <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} />
          </h2>
          <p className="ui-m-0 ui-mt-1 text-sm text-text-muted">
            Run single-choice, multi-choice, or revealable quiz polls synchronized across attendee
            devices and presenter mode.
          </p>
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => void refresh()}>
            <RefreshCw className="size-4" aria-hidden="true" />
            Refresh
          </Button>
          <Button asChild size="sm" variant="outline">
            <Link to={`/admin/events/${encodeURIComponent(eventId)}/live-polls/present`}>
              <MonitorPlay className="size-4" aria-hidden="true" />
              Open presenter view
            </Link>
          </Button>
          <Button
            type="button"
            size="sm"
            variant="primary"
            onClick={() => {
              setEditingPoll(null);
              setFormOpen(true);
            }}
          >
            <Plus className="size-4" aria-hidden="true" />
            Create poll
          </Button>
        </div>
      </div>

      {analytics ? (
        <div className="poll-analytics-strip ui-mt-4">
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <div className="text-xs text-text-muted">Total active polls</div>
            <div className="ui-mt-1 text-lg font-semibold tabular-nums text-text-strong">
              {analytics.total_polls_count}
            </div>
          </div>
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <div className="text-xs text-text-muted">Open right now</div>
            <div className="ui-mt-1 text-lg font-semibold tabular-nums text-text-strong">
              {analytics.open_polls_count}
            </div>
          </div>
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <div className="text-xs text-text-muted">Unique poll voters</div>
            <div className="ui-mt-1 text-lg font-semibold tabular-nums text-text-strong">
              {analytics.unique_voters_count}
            </div>
          </div>
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <div className="text-xs text-text-muted">Participation rate</div>
            <div className="ui-mt-1 text-lg font-semibold tabular-nums text-text-strong">
              {analytics.overall_participation_rate_pct.toFixed(1)}%
            </div>
          </div>
        </div>
      ) : null}

      <div className="ui-mt-4 ui-flex ui-items-center ui-justify-between ui-gap-2">
        <span className="text-xs text-text-muted">
          Showing {polls.length} {showArchived ? 'total' : 'non-archived'} poll(s)
        </span>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => setShowArchived((prev) => !prev)}
        >
          {showArchived ? 'Hide archived' : 'Show archived'}
        </Button>
      </div>

      {statusMessage ? (
        <Alert tone="success" className="ui-mt-3">
          {statusMessage}
        </Alert>
      ) : null}

      {actionError ? (
        <Alert tone="destructive" className="ui-mt-3">
          {actionError}
        </Alert>
      ) : null}

      {loading && !data ? (
        <div className="ui-mt-4">
          <LoadingState label="Loading organizer polls…" />
        </div>
      ) : error && !data ? (
        <Alert tone="destructive" className="ui-mt-4">
          {error}
        </Alert>
      ) : polls.length === 0 ? (
        <div className="ui-mt-4">
          <EmptyState
            title="No polls created yet"
            description="Create a single-choice poll, multi-choice poll, or mini-quiz to engage attendees live."
          />
        </div>
      ) : (
        <div className="ui-mt-4 ui-flex ui-flex-col ui-gap-3">
          {polls.map((poll) => {
            const busy = busyPollId === poll.id;
            const maxVotes = Math.max(poll.total_voters, 1);
            const canOpen =
              (poll.status === 'draft' || poll.status === 'closed') && !poll.answer_revealed_at;
            const canReveal = poll.poll_kind === 'quiz' && !poll.answer_revealed_at && (poll.status === 'open' || poll.status === 'closed');

            return (
              <Card compact key={poll.id} className="ui-flex ui-flex-col ui-gap-3">
                <div className="poll-card-header">
                  <div className="poll-meta-row">
                    <StatusPill tone={pollStatusTone(poll.status)}>{poll.status}</StatusPill>
                    <Badge tone="outline">
                      {poll.poll_kind === 'quiz'
                        ? 'Mini-quiz'
                        : poll.poll_kind === 'multi_choice'
                          ? `Multi (up to ${poll.max_selections})`
                          : 'Single choice'}
                    </Badge>
                    <Badge tone="neutral">
                      {poll.is_anonymous ? (
                        <>
                          <EyeOff className="size-3.5" aria-hidden="true" /> Anonymous
                        </>
                      ) : (
                        <>
                          <Users className="size-3.5" aria-hidden="true" /> Identified
                        </>
                      )}
                    </Badge>
                    {poll.answer_revealed_at ? (
                      <Badge tone="neutral">
                        <CheckCircle2 className="size-3.5" aria-hidden="true" /> Revealed
                      </Badge>
                    ) : null}
                    {poll.session_title ? (
                      <Badge tone="neutral">Talk: {poll.session_title}</Badge>
                    ) : null}
                  </div>

                  <span className="text-xs font-medium tabular-nums text-text-muted">
                    {poll.total_voters} votes · {poll.participation_rate_pct.toFixed(1)}%
                    participation
                    {poll.quiz_accuracy_pct !== null
                      ? ` · ${poll.quiz_accuracy_pct.toFixed(1)}% correct`
                      : ''}
                  </span>
                </div>

                <div>
                  <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                    {poll.question}
                  </h3>
                  {poll.description ? (
                    <p className="ui-m-0 ui-mt-1 text-sm text-text-muted">{poll.description}</p>
                  ) : null}
                </div>

                <div className="ui-flex ui-flex-col ui-gap-2">
                  {poll.options.map((opt) => (
                    <div
                      key={opt.id}
                      className={`poll-option-result-row ${opt.is_correct ? 'is-correct' : ''}`}
                    >
                      <div className="poll-option-result-head">
                        <div className="ui-flex ui-items-center ui-gap-2">
                          <span className="text-sm font-medium text-text-strong">{opt.label}</span>
                          {opt.is_correct ? (
                            <Badge tone="neutral">
                              <CheckCircle2 className="size-3.5" aria-hidden="true" />
                              Correct key
                            </Badge>
                          ) : null}
                        </div>
                        <span className="poll-option-stats text-xs font-semibold text-text-strong">
                          {opt.vote_count} ({opt.vote_pct.toFixed(0)}%)
                        </span>
                      </div>
                      <progress
                        className="poll-result-progress"
                        value={opt.vote_count}
                        max={maxVotes}
                        aria-label={`${opt.label}: ${opt.vote_pct.toFixed(0)}%`}
                      />
                    </div>
                  ))}
                </div>

                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-end ui-gap-2">
                  {poll.status !== 'archived' ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={() => {
                        setEditingPoll(poll);
                        setFormOpen(true);
                      }}
                    >
                      <Pencil className="size-4" aria-hidden="true" />
                      Edit
                    </Button>
                  ) : null}

                  {!poll.is_anonymous ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={() => setVotersPoll(poll)}
                    >
                      <Users className="size-4" aria-hidden="true" />
                      Voters ({poll.total_voters})
                    </Button>
                  ) : null}

                  {canOpen ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="primary"
                      loading={busy}
                      onClick={() =>
                        void handleLifecycle(
                          poll,
                          () => openAdminEventPoll(eventId, poll.id),
                          `Opened "${poll.question}".`,
                        )
                      }
                    >
                      <Play className="size-4" aria-hidden="true" />
                      {poll.status === 'closed' ? 'Reopen poll' : 'Open poll'}
                    </Button>
                  ) : null}

                  {poll.status === 'open' ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      loading={busy}
                      onClick={() =>
                        void handleLifecycle(
                          poll,
                          () => closeAdminEventPoll(eventId, poll.id),
                          `Closed "${poll.question}".`,
                        )
                      }
                    >
                      <Square className="size-4" aria-hidden="true" />
                      Close poll
                    </Button>
                  ) : null}

                  {canReveal ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      loading={busy}
                      onClick={() => setConfirmRevealPoll(poll)}
                    >
                      <CheckCircle2 className="size-4" aria-hidden="true" />
                      Reveal answer
                    </Button>
                  ) : null}

                  {poll.status === 'draft' || poll.status === 'closed' ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="destructive-outline"
                      disabled={busy}
                      onClick={() => setConfirmArchivePoll(poll)}
                    >
                      <Archive className="size-4" aria-hidden="true" />
                      Archive
                    </Button>
                  ) : null}

                  {poll.status === 'archived' ? (
                    <span className="ui-flex ui-items-center ui-gap-1 text-xs text-text-muted">
                      <Lock className="size-3.5" aria-hidden="true" /> Archived
                    </span>
                  ) : null}
                </div>
              </Card>
            );
          })}
        </div>
      )}

      <AdminPollFormModal
        open={formOpen}
        eventId={eventId}
        editingPoll={editingPoll}
        onClose={() => {
          setFormOpen(false);
          setEditingPoll(null);
        }}
        onSaved={(_saved, isNew) => {
          setFormOpen(false);
          setEditingPoll(null);
          setStatusMessage(isNew ? 'Draft poll created.' : 'Poll settings updated.');
          void refresh();
        }}
      />

      <AdminPollVotersModal
        open={votersPoll !== null}
        eventId={eventId}
        poll={votersPoll}
        onClose={() => setVotersPoll(null)}
      />

      <ConfirmDialog
        open={confirmRevealPoll !== null}
        title="Reveal quiz answer?"
        description="Revealing the correct answer closes voting if this quiz is still open and shares the answer key with attendees immediately."
        confirmLabel="Reveal answer"
        busy={confirmRevealPoll !== null && busyPollId === confirmRevealPoll.id}
        onConfirm={() => {
          if (!confirmRevealPoll) return;
          const target = confirmRevealPoll;
          setConfirmRevealPoll(null);
          void handleLifecycle(
            target,
            () => revealAdminQuizPoll(eventId, target.id),
            `Revealed answer for "${target.question}".`,
          );
        }}
        onCancel={() => setConfirmRevealPoll(null)}
      />

      <ConfirmDialog
        open={confirmArchivePoll !== null}
        title="Archive poll?"
        description="Archived polls are hidden from the active organizer and attendee lists while preserving historical vote metrics."
        confirmLabel="Archive"
        destructive
        busy={confirmArchivePoll !== null && busyPollId === confirmArchivePoll.id}
        onConfirm={() => {
          if (!confirmArchivePoll) return;
          const target = confirmArchivePoll;
          setConfirmArchivePoll(null);
          void handleLifecycle(
            target,
            () => archiveAdminEventPoll(eventId, target.id),
            `Archived "${target.question}".`,
          );
        }}
        onCancel={() => setConfirmArchivePoll(null)}
      />
    </Card>
    </div>
  );
}
