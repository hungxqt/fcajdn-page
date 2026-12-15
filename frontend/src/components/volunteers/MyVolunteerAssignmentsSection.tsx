import { useCallback, useEffect, useId, useState } from 'react';
import { HandHeart, Undo2 } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { StatusPill } from '../ui/StatusPill';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange } from '../../lib/format';
import {
  listMyVolunteerAssignments,
  withdrawMyVolunteerAssignment,
} from '../../lib/volunteersApi';
import type { MyVolunteerAssignmentView } from '../../types/api';
import {
  volunteerAssignmentStatusLabel,
  volunteerAssignmentTone,
} from './volunteerDisplay';

export interface MyVolunteerAssignmentsSectionProps {
  nowMs: number;
}

/**
 * Displays the member's volunteer shifts/applications on `/me`.
 * Renders nothing when the member has no volunteer assignments or if mocked feeds omit the endpoint.
 */
export function MyVolunteerAssignmentsSection({ nowMs }: MyVolunteerAssignmentsSectionProps) {
  const headingId = useId();
  const [assignments, setAssignments] = useState<MyVolunteerAssignmentView[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [withdrawTarget, setWithdrawTarget] = useState<MyVolunteerAssignmentView | null>(null);
  const [withdrawing, setWithdrawing] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const loadAssignments = useCallback(async (signal?: AbortSignal) => {
    try {
      const res = await listMyVolunteerAssignments({ page: 1, page_size: 20, signal });
      if (signal?.aborted || !res || !Array.isArray(res.data)) return;
      setAssignments(res.data);
    } catch {
      if (!signal?.aborted) {
        setAssignments([]);
      }
    } finally {
      if (!signal?.aborted) {
        setLoaded(true);
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAssignments(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAssignments]);

  useEventStream({
    module: 'realtime.volunteers',
    topics: ['me:volunteers'],
    onEvent: () => void loadAssignments(),
    onResync: () => void loadAssignments(),
  });

  if (!loaded || assignments.length === 0) {
    return null;
  }

  const handleConfirmWithdraw = async () => {
    if (!withdrawTarget || withdrawing) return;
    setWithdrawing(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      await withdrawMyVolunteerAssignment(withdrawTarget.event.id);
      setActionSuccess(
        `Withdrew volunteer application for "${withdrawTarget.role_title}" (${withdrawTarget.event.title}).`,
      );
      setWithdrawTarget(null);
      await loadAssignments();
    } catch (err) {
      setWithdrawTarget(null);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  return (
    <section
      aria-labelledby={headingId}
      className="ui-flex ui-flex-col ui-gap-4"
      data-slot="my-volunteer-assignments"
    >
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <h2
          id={headingId}
          className="ui-m-0 inline-flex items-center gap-2 text-lg font-semibold tracking-heading text-text-strong"
        >
          <HandHeart className="size-5 shrink-0" aria-hidden="true" />
          Volunteer shifts
        </h2>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <ul aria-label="Volunteer shifts" className="ui-m-0 grid list-none ui-gap-3 p-0">
        {assignments.map((item) => {
          const eventStarted = Date.parse(item.event.starts_at) <= nowMs;
          const canWithdraw =
            item.status === 'pending' || (item.status === 'approved' && !eventStarted);
          return (
            <li key={item.id} className="min-w-0">
              <Card>
                <div className="ui-flex ui-flex-col ui-gap-3">
                  <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                    <div className="min-w-0">
                      <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                        <Link
                          to={`/events/${encodeURIComponent(item.event.id)}`}
                          className="text-text-strong no-underline hover:underline"
                        >
                          {item.event.title}
                        </Link>
                      </h3>
                      <p className="ui-m-0 ui-mt-1 text-sm text-text-muted">
                        Role: <strong className="text-text-strong">{item.role_title}</strong>
                      </p>
                      <p className="ui-m-0 ui-mt-0.5 text-xs text-text-subtle">
                        {formatDateRange(item.event.starts_at, item.event.ends_at)}
                      </p>
                    </div>
                    <StatusPill tone={volunteerAssignmentTone(item.status)}>
                      {volunteerAssignmentStatusLabel(item.status)}
                    </StatusPill>
                  </div>

                  {item.briefing_note ? (
                    <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3 text-sm text-text-default break-words">
                      <span className="font-medium text-text-strong">Briefing note:</span>{' '}
                      {item.briefing_note}
                    </div>
                  ) : null}

                  <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                    <Button asChild variant="outline" size="sm" className="min-h-control-md sm:min-h-0">
                      <Link to={`/me/events/${encodeURIComponent(item.event.id)}`}>
                        Open event details
                      </Link>
                    </Button>
                    {canWithdraw ? (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="min-h-control-md sm:min-h-0"
                        onClick={() => setWithdrawTarget(item)}
                      >
                        <Undo2 size={14} aria-hidden="true" />
                        Withdraw volunteer application
                      </Button>
                    ) : null}
                  </div>
                </div>
              </Card>
            </li>
          );
        })}
      </ul>

      <ConfirmDialog
        open={Boolean(withdrawTarget)}
        title="Withdraw volunteer application?"
        description={
          withdrawTarget
            ? `Withdraw your volunteer application for "${withdrawTarget.role_title}" at ${withdrawTarget.event.title}?`
            : ''
        }
        confirmLabel="Withdraw"
        cancelLabel="Keep"
        destructive
        busy={withdrawing}
        onConfirm={() => void handleConfirmWithdraw()}
        onCancel={() => {
          if (!withdrawing) setWithdrawTarget(null);
        }}
      />
    </section>
  );
}
