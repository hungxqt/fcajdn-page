import { Link } from 'react-router-dom';
import { PlusCircle, RotateCcw } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import {
  EXTRA_SLOT_PENDING_NOTICE,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatEventDateTime,
} from '../../../lib/format';
import type { RegistrationDetailController } from './useRegistrationDetailPage';
import type { RegistrationDetailDerived } from './derived';

export function RegistrationApplicationDetails({
  controller: c,
  derived: d,
}: {
  controller: RegistrationDetailController;
  derived: RegistrationDetailDerived;
}) {
  const { registration, setRevokeReason, setRevokeError, setRevokeModalOpen, setGrantReason,
    setGrantError, setGrantModalOpen, submitting } = c;
  const { extraSlotEffectiveStatus, canRevokeExtraSlot, isPastOrInactiveEvent, isOwnApplication,
    canGrantExtraSlot, promoModeText, hasActiveAllocatedExtraSlot } = d;
  if (!registration) return null;
  return (
    <>
    {(registration.extra_slot || registration.status === 'pending') ? (
      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div className="flex flex-col gap-2">
            <h2 className="card-subtitle mb-0">Targeted extra slot</h2>
            {registration.extra_slot ? (
              <div className="flex flex-col gap-1 text-sm">
                <div className="flex items-center gap-2 flex-wrap">
                  <Badge tone={extraSlotStatusBadgeTone(extraSlotEffectiveStatus ?? '')}>
                    {extraSlotStatusLabel(extraSlotEffectiveStatus ?? '')}
                  </Badge>
                  <span className="text-xs text-muted tabular-nums">
                    Allocated at {formatEventDateTime(registration.extra_slot.granted_at)}
                  </span>
                </div>
                <div className="text-xs text-secondary pre-wrap-break mt-1">
                  <strong>Allocation reason:</strong> {registration.extra_slot.grant_reason}
                </div>
                {hasActiveAllocatedExtraSlot && registration.status === 'pending' ? (
                  <div className="text-xs text-subtle mt-1">
                    {EXTRA_SLOT_PENDING_NOTICE}
                  </div>
                ) : registration.extra_slot.status === 'allocated' && isPastOrInactiveEvent ? (
                  <div className="text-xs text-subtle mt-1">
                    An unused extra slot expires when the event starts or closes and cannot
                    be consumed or revoked.
                  </div>
                ) : null}
              </div>
            ) : (
              <p className="text-xs text-muted m-0">
                This application is currently reviewed against general capacity. If the event is full but you need to add
                a targeted slot for this applicant, you can allocate a targeted extra slot before approving.
              </p>
            )}
          </div>

          <div className="flex flex-col items-end gap-1">
            {registration.extra_slot &&
              (registration.extra_slot.status === 'allocated' ||
                extraSlotEffectiveStatus === 'allocated') ? (
              <>
                <Button
                  size="sm"
                  variant="destructive-outline"
                  disabled={!canRevokeExtraSlot || submitting !== null}
                  onClick={() => {
                    setRevokeReason('');
                    setRevokeError(null);
                    setRevokeModalOpen(true);
                  }}
                >
                  <RotateCcw size={14} aria-hidden="true" />
                  Revoke extra slot
                </Button>
                {isOwnApplication ? (
                  <span className="text-xs text-subtle">
                    You cannot revoke your own slot.
                  </span>
                ) : isPastOrInactiveEvent ? (
                  <span className="text-xs text-subtle">
                    The extra slot expired when the event started or closed.
                  </span>
                ) : null}
              </>
            ) : registration.status === 'pending' ? (
              <>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!canGrantExtraSlot || submitting !== null}
                  onClick={() => {
                    setGrantReason('');
                    setGrantError(null);
                    setGrantModalOpen(true);
                  }}
                >
                  <PlusCircle size={14} aria-hidden="true" />
                  Allocate targeted extra slot
                </Button>
                {isPastOrInactiveEvent ? (
                  <span className="text-xs text-subtle">
                    The event has started or closed, so extra slots cannot be allocated.
                  </span>
                ) : isOwnApplication ? (
                  <span className="text-xs text-subtle">
                    You cannot allocate an extra slot to yourself.
                  </span>
                ) : null}
              </>
            ) : null}
          </div>
        </div>
      </Card>
    ) : null}

    <Card>
      <h2 className="card-subtitle">Reason for attending &amp; application source</h2>
      {registration.application ? (
        <p className="m-0 pre-wrap-break leading-relaxed">
          {registration.application.reason}
        </p>
      ) : (
        <p className="text-muted m-0">
          Direct registration (earlier version). No attendance reason on record.
        </p>
      )}
      {registration.application?.source_type === 'speaker_fallback' ? (
        <p className="text-sm mt-3 mb-0">
          <strong>Source:</strong> fallback from a rejected speaker proposal
          {registration.application.source_speaker_submission_id ? (
            <>
              {' '}
              (
              <Link
                to={`/admin/submissions/${registration.application.source_speaker_submission_id}`}
                className="link-underline"
              >
                view speaker proposal
              </Link>
              )
            </>
          ) : null}
          .
        </p>
      ) : null}
      {registration.application?.waitlisted_at ? (
        <div className="text-sm mt-3 flex flex-col gap-1">
          <div>
            <strong>Joined waitlist:</strong>{' '}
            {formatEventDateTime(registration.application.waitlisted_at)}
            {registration.application.original_waitlist_position
              ? ` (original FIFO position #${registration.application.original_waitlist_position})`
              : ''}
          </div>
          {registration.application.promoted_at ? (
            <div>
              <strong>Moved to review:</strong>{' '}
              {formatEventDateTime(registration.application.promoted_at)} ·{' '}
              {promoModeText ? `${promoModeText} · ` : ''}
              {registration.application.promoted_by
                ? `by ${registration.application.promoted_by.name}`
                : 'automatically in FIFO order'}
            </div>
          ) : null}
          {registration.application.promotion_override_reason ? (
            <div>
              <strong>Waitlist priority override reason:</strong>{' '}
              {registration.application.promotion_override_reason}
            </div>
          ) : null}
          {registration.status === 'pending' ? (
            <Alert tone="info">
              An application moved from the waitlist does not hold a seat automatically. The attendance slot is only
              confirmed when an admin approves it.
            </Alert>
          ) : null}
        </div>
      ) : null}
      {registration.application?.approval_priority_overridden ? (
        <div className="text-sm mt-3 note-box">
          <div>
            <strong>Priority override audit:</strong> Approved at priority rank #
            {registration.application.approval_priority_rank_at_decision ?? '—'}
          </div>
          {registration.application.approval_override_reason ? (
            <div className="mt-1">
              <strong>Priority override reason:</strong>{' '}
              {registration.application.approval_override_reason}
            </div>
          ) : null}
        </div>
      ) : null}
    </Card>
    </>
  );
}
