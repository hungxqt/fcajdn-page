import { useEffect, useState } from 'react';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { listAdminPollVoters } from '../../lib/livePollsApi';
import type { AdminEventPollView, PollVotersListView } from '../../types/generated';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Modal } from '../ui/Modal';

export interface AdminPollVotersModalProps {
  open: boolean;
  eventId: string;
  poll: AdminEventPollView | null;
  onClose: () => void;
}

function AdminPollVotersBody({
  eventId,
  poll,
}: {
  eventId: string;
  poll: AdminEventPollView;
}) {
  const [page, setPage] = useState(1);
  const [data, setData] = useState<PollVotersListView | null>(null);
  const [loading, setLoading] = useState(!poll.is_anonymous);
  const [error, setError] = useState<string | null>(
    poll.is_anonymous ? 'This poll is anonymous; individual voters cannot be viewed.' : null,
  );

  useEffect(() => {
    if (poll.is_anonymous) return;

    const controller = new AbortController();
    void listAdminPollVoters(eventId, poll.id, {
      page,
      per_page: 50,
      signal: controller.signal,
    })
      .then((res) => {
        if (!controller.signal.aborted) {
          setData(res);
          setError(null);
          setLoading(false);
        }
      })
      .catch((err) => {
        if (!controller.signal.aborted) {
          setError(getFriendlyErrorMessage(err));
          setLoading(false);
        }
      });

    return () => controller.abort();
  }, [eventId, poll.id, poll.is_anonymous, page]);

  const optionLabelMap = new Map(poll.options.map((o) => [o.id, o.label]));
  const totalPages = data ? Math.max(1, Math.ceil(data.total / data.per_page)) : 1;

  if (loading && !data) {
    return <LoadingState label="Loading voter breakdown…" />;
  }
  if (error) {
    return <Alert tone="destructive">{error}</Alert>;
  }
  if (!data || data.voters.length === 0) {
    return (
      <EmptyState
        title="No votes recorded yet"
        description="Voters appear here once eligible participants submit a response."
      />
    );
  }

  return (
    <div className="ui-flex ui-flex-col ui-gap-3">
      <div className="ui-flex ui-items-center ui-justify-between text-xs text-text-muted">
        <span>{data.total} total voters (identified poll, names only)</span>
        <span>
          Page {data.page} of {totalPages}
        </span>
      </div>

      <div className="ui-flex ui-flex-col ui-gap-2 max-h-96 overflow-y-auto">
        {data.voters.map((voter) => (
          <div
            key={`${voter.user_id}-${voter.voted_at}`}
            className="rounded-md border border-solid border-border-hairline bg-surface-base p-3"
          >
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
              <div className="ui-flex ui-items-center ui-gap-2">
                <span className="text-sm font-semibold text-text-strong">{voter.name}</span>
                <Badge tone="outline">{voter.participation_role}</Badge>
              </div>
              <span className="text-xs text-text-muted">
                {formatEventDateTime(voter.voted_at)}
              </span>
            </div>
            <div className="ui-mt-2 ui-flex ui-flex-wrap ui-gap-1">
              {voter.selected_option_ids.map((optId) => (
                <Badge key={optId} tone="neutral">
                  {optionLabelMap.get(optId) ?? optId}
                </Badge>
              ))}
            </div>
          </div>
        ))}
      </div>

      {totalPages > 1 ? (
        <div className="ui-flex ui-items-center ui-justify-end ui-gap-2">
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={page <= 1 || loading}
            onClick={() => {
              setLoading(true);
              setPage((p) => Math.max(1, p - 1));
            }}
          >
            Previous
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={page >= totalPages || loading}
            onClick={() => {
              setLoading(true);
              setPage((p) => p + 1);
            }}
          >
            Next
          </Button>
        </div>
      ) : null}
    </div>
  );
}

export function AdminPollVotersModal({
  open,
  eventId,
  poll,
  onClose,
}: AdminPollVotersModalProps) {
  return (
    <Modal
      open={open}
      title={poll ? `Voter breakdown — ${poll.question}` : 'Voter breakdown'}
      onClose={onClose}
      size="lg"
      footer={
        <Button type="button" variant="secondary" onClick={onClose}>
          Close
        </Button>
      }
    >
      {open && poll ? (
        <AdminPollVotersBody
          key={`${poll.id}-${poll.total_voters}`}
          eventId={eventId}
          poll={poll}
        />
      ) : null}
    </Modal>
  );
}
