import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { HandHeart, Info, Undo2 } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { StatusPill } from '../ui/StatusPill';
import { useSafeAuthUser } from '../admin/useSafeAuthUser';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useEventStarted } from '../../lib/useEventStarted';
import {
  applyForVolunteerRole,
  getPublicEventVolunteerRoles,
  withdrawMyVolunteerAssignment,
} from '../../lib/volunteersApi';
import { countChars } from '../../lib/validation';
import type { VolunteerAssignmentView, VolunteerRoleView } from '../../types/api';
import {
  volunteerAssignmentStatusLabel,
  volunteerAssignmentTone,
} from './volunteerDisplay';

const MOTIVATION_MAX_CHARS = 2000;

export interface EventVolunteerSectionProps {
  eventId: string;
  eventStatus: string;
  eventStartsAt: string;
  locationPathWithSearch?: string;
  isAuthenticated?: boolean;
}

/**
 * Displays published open volunteer roles and the member's own volunteer assignment
 * state (completely decoupled from attendee registration and speaker proposals).
 */
export function EventVolunteerSection({
  eventId,
  eventStatus,
  eventStartsAt,
  locationPathWithSearch,
  isAuthenticated,
}: EventVolunteerSectionProps) {
  const safeUser = useSafeAuthUser();
  const signedIn = isAuthenticated ?? Boolean(safeUser);
  const sectionHeadingId = useId();
  const motivationFieldId = useId();

  const [roles, setRoles] = useState<VolunteerRoleView[]>([]);
  const [myAssignment, setMyAssignment] = useState<VolunteerAssignmentView | null>(null);
  const [loaded, setLoaded] = useState(false);

  const [selectedRole, setSelectedRole] = useState<VolunteerRoleView | null>(null);
  const [motivation, setMotivation] = useState('');
  const [motivationError, setMotivationError] = useState<string | undefined>(undefined);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const [withdrawOpen, setWithdrawOpen] = useState(false);
  const [withdrawing, setWithdrawing] = useState(false);

  const [bannerSuccess, setBannerSuccess] = useState<string | null>(null);
  const [bannerError, setBannerError] = useState<string | null>(null);

  const eventStarted = useEventStarted(eventStartsAt);
  const loadedRef = useRef(loaded);
  useEffect(() => {
    loadedRef.current = loaded;
  }, [loaded]);

  const loadVolunteerRoles = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      try {
        const res = await getPublicEventVolunteerRoles(eventId, signal);
        if (signal?.aborted || !res || !Array.isArray(res.roles)) return;
        setRoles(res.roles);
        setMyAssignment(res.my_assignment ?? null);
      } catch {
        // Non-blocking section: hide cleanly when unavailable.
        if (!signal?.aborted && !(silent && loadedRef.current)) {
          setRoles([]);
          setMyAssignment(null);
        }
      } finally {
        if (!signal?.aborted) {
          setLoaded(true);
        }
      }
    },
    [eventId],
  );

  useEventStream({
    module: 'realtime.volunteers',
    topics: [`event:${eventId}:volunteers`, ...(signedIn ? ['me:volunteers'] : [])],
    onEvent: () => void loadVolunteerRoles(undefined, true),
    onResync: () => void loadVolunteerRoles(undefined, true),
  });

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadVolunteerRoles(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadVolunteerRoles]);

  const openRoles = roles.filter((role) => role.status === 'open');
  if (!loaded || (openRoles.length === 0 && !myAssignment)) {
    return null;
  }

  const hasActiveAssignment = Boolean(
    myAssignment &&
      (myAssignment.status === 'pending' ||
        myAssignment.status === 'approved' ||
        myAssignment.status === 'completed' ||
        myAssignment.status === 'no_show'),
  );
  const canApply = eventStatus === 'published' && !hasActiveAssignment;
  const canWithdraw = Boolean(
    myAssignment &&
      (myAssignment.status === 'pending' ||
        (myAssignment.status === 'approved' && !eventStarted)),
  );

  const openApplyModal = (role: VolunteerRoleView) => {
    setSelectedRole(role);
    setMotivation('');
    setMotivationError(undefined);
    setApplyError(null);
    setBannerError(null);
  };

  const validateMotivation = (value: string): string | undefined => {
    if (value.includes('\0')) {
      return 'Motivation contains an unsupported character.';
    }
    if (countChars(value.trim()) > MOTIVATION_MAX_CHARS) {
      return `Motivation note must not exceed ${MOTIVATION_MAX_CHARS} characters.`;
    }
    return undefined;
  };

  const handleApplySubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!selectedRole || submitting) return;

    const fieldErr = validateMotivation(motivation);
    if (fieldErr) {
      setMotivationError(fieldErr);
      document.getElementById(motivationFieldId)?.focus();
      return;
    }

    setSubmitting(true);
    setApplyError(null);
    setBannerSuccess(null);
    try {
      const trimmed = motivation.trim();
      const created = await applyForVolunteerRole(eventId, {
        role_id: selectedRole.id,
        motivation: trimmed || null,
      });
      setMyAssignment(created);
      setSelectedRole(null);
      setBannerSuccess(`Volunteer application submitted for ${created.role_title}.`);
      await loadVolunteerRoles();
    } catch (err) {
      setApplyError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleConfirmWithdraw = async () => {
    if (withdrawing) return;
    setWithdrawing(true);
    setBannerError(null);
    setBannerSuccess(null);
    try {
      const updated = await withdrawMyVolunteerAssignment(eventId);
      setMyAssignment(updated);
      setWithdrawOpen(false);
      setBannerSuccess('Your volunteer assignment was withdrawn.');
      await loadVolunteerRoles();
    } catch (err) {
      setWithdrawOpen(false);
      setBannerError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  const loginTarget = `/login?next=${encodeURIComponent(
    locationPathWithSearch || `/events/${encodeURIComponent(eventId)}`,
  )}`;

  return (
    <section
      aria-labelledby={sectionHeadingId}
      className="ui-flex ui-flex-col ui-gap-4"
      data-slot="event-volunteer-section"
    >
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <h2
          id={sectionHeadingId}
          className="ui-m-0 inline-flex items-center gap-2 text-lg font-semibold tracking-heading text-text-strong"
        >
          <HandHeart className="size-5 shrink-0" aria-hidden="true" />
          Volunteer opportunities
        </h2>
        <span className="text-xs text-text-subtle">
          Volunteering works alongside attendee tickets and speaker talks.
        </span>
      </div>

      {bannerSuccess ? <Alert tone="success">{bannerSuccess}</Alert> : null}
      {bannerError ? <Alert tone="destructive">{bannerError}</Alert> : null}

      {myAssignment ? (
        <Card data-slot="my-volunteer-assignment-card">
          <div className="ui-flex ui-flex-col ui-gap-3">
            <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
              <div className="min-w-0">
                <p className="ui-m-0 text-xs uppercase tracking-wider text-text-subtle">
                  Your volunteer application
                </p>
                <h3 className="ui-m-0 ui-mt-1 text-base font-semibold text-text-strong">
                  {myAssignment.role_title}
                </h3>
              </div>
              <StatusPill tone={volunteerAssignmentTone(myAssignment.status)}>
                {volunteerAssignmentStatusLabel(myAssignment.status)}
              </StatusPill>
            </div>

            {myAssignment.briefing_note ? (
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3 text-sm">
                <p className="ui-m-0 inline-flex items-center gap-1.5 font-medium text-text-strong">
                  <Info size={14} aria-hidden="true" />
                  Organizer briefing note
                </p>
                <p className="ui-m-0 ui-mt-1 whitespace-pre-wrap break-words text-text-default">
                  {myAssignment.briefing_note}
                </p>
              </div>
            ) : null}

            {myAssignment.motivation ? (
              <p className="ui-m-0 text-sm text-text-muted break-words">
                <span className="font-medium text-text-strong">Your note:</span>{' '}
                {myAssignment.motivation}
              </p>
            ) : null}

            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 text-xs text-text-subtle">
              <span>
                Submitted {formatEventDateTime(myAssignment.created_at)}
                {myAssignment.reviewed_at
                  ? ` · Reviewed ${formatEventDateTime(myAssignment.reviewed_at)}`
                  : ''}
              </span>
              {canWithdraw ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="min-h-control-md sm:min-h-0"
                  onClick={() => setWithdrawOpen(true)}
                >
                  <Undo2 size={14} aria-hidden="true" />
                  Withdraw volunteer application
                </Button>
              ) : null}
            </div>
          </div>
        </Card>
      ) : null}

      {openRoles.length > 0 ? (
        <ul className="ui-m-0 grid list-none ui-gap-3 p-0 sm:grid-cols-2">
          {openRoles.map((role) => {
            const isFull = role.remaining_slots <= 0;
            const slotText = isFull
              ? 'All slots filled'
              : `${role.remaining_slots} of ${role.capacity} ${role.capacity === 1 ? 'slot' : 'slots'} remaining`;
            return (
              <li key={role.id} className="min-w-0">
                <Card className="h-full">
                  <div className="ui-flex h-full ui-flex-col ui-justify-between ui-gap-3">
                    <div className="ui-flex ui-flex-col ui-gap-2">
                      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                        <h3 className="ui-m-0 text-base font-semibold text-text-strong break-words">
                          {role.title}
                        </h3>
                        <Badge tone={isFull ? 'outline' : 'ink'}>{slotText}</Badge>
                      </div>
                      {role.description ? (
                        <p className="ui-m-0 text-sm text-text-muted whitespace-pre-wrap break-words">
                          {role.description}
                        </p>
                      ) : null}
                      <progress
                        className="h-2 w-full overflow-hidden rounded-full accent-action-primary"
                        max={Math.max(1, role.capacity)}
                        value={Math.min(role.approved_count, role.capacity)}
                        aria-label={`${role.title}: ${role.approved_count} of ${role.capacity} slots filled`}
                      />
                    </div>

                    {canApply && !isFull ? (
                      <div className="pt-1">
                        {signedIn ? (
                          <Button
                            type="button"
                            variant="outline"
                            className="min-h-control-md w-full sm:w-auto"
                            onClick={() => openApplyModal(role)}
                          >
                            Volunteer for {role.title}
                          </Button>
                        ) : (
                          <Button
                            asChild
                            variant="outline"
                            className="min-h-control-md w-full sm:w-auto"
                          >
                            <Link to={loginTarget}>Sign in to volunteer</Link>
                          </Button>
                        )}
                      </div>
                    ) : null}
                  </div>
                </Card>
              </li>
            );
          })}
        </ul>
      ) : null}

      <Modal
        open={Boolean(selectedRole)}
        title={selectedRole ? `Apply to volunteer — ${selectedRole.title}` : 'Apply to volunteer'}
        onClose={() => {
          if (!submitting) setSelectedRole(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={submitting}
              onClick={() => setSelectedRole(null)}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="volunteer-apply-form"
              loading={submitting}
            >
              Submit volunteer application
            </Button>
          </>
        }
      >
        {selectedRole ? (
          <form
            id="volunteer-apply-form"
            className="form-stack"
            onSubmit={handleApplySubmit}
            noValidate
          >
            {applyError ? <Alert tone="destructive">{applyError}</Alert> : null}
            <p className="ui-m-0 text-sm text-text-muted">
              Applying as a volunteer keeps any attendee ticket or speaker submission intact.
            </p>
            {selectedRole.description ? (
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3 text-sm text-text-default">
                {selectedRole.description}
              </div>
            ) : null}
            <TextareaField
              id={motivationFieldId}
              name="motivation"
              label="Why would you like to help with this role? (optional)"
              rows={4}
              maxLength={MOTIVATION_MAX_CHARS}
              autoFocus
              disabled={submitting}
              value={motivation}
              aria-invalid={Boolean(motivationError)}
              onBlur={() => setMotivationError(validateMotivation(motivation))}
              onChange={(e) => {
                const next = e.target.value;
                setMotivation(next);
                if (motivationError) {
                  setMotivationError(validateMotivation(next));
                }
              }}
              error={motivationError}
              persistentHint
              hint={`${countChars(motivation.trim())} / ${MOTIVATION_MAX_CHARS} characters`}
            />
          </form>
        ) : null}
      </Modal>

      <ConfirmDialog
        open={withdrawOpen}
        title="Withdraw volunteer application?"
        description={
          myAssignment
            ? `Withdrawing removes your "${myAssignment.role_title}" volunteer ${
                myAssignment.status === 'approved' ? 'assignment' : 'application'
              }. You can still keep your attendee ticket or apply again if slots remain open.`
            : ''
        }
        confirmLabel="Withdraw application"
        cancelLabel="Keep application"
        destructive
        busy={withdrawing}
        onConfirm={() => void handleConfirmWithdraw()}
        onCancel={() => {
          if (!withdrawing) setWithdrawOpen(false);
        }}
      />
    </section>
  );
}
