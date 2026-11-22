import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket, Users } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import {
  formatEventDateTime,
  getExtraSlotPendingNotice,
  getWaitlistNotice,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type {
  EventView,
  RegistrationView,
  UserView,
  ViewerParticipationView,
} from '../../types/api';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';

interface EventParticipationSidebarProps {
  event: EventView;
  user: UserView | null;
  locationPathWithSearch: string;
  canExportIcs: boolean;
  downloadingIcs: boolean;
  isPublished: boolean;
  cancelWindowClosed: boolean;
  withdrawWindowClosed: boolean;
  speakerQuotaFull: boolean;
  canAttend: boolean;
  canJoinWaitlist: boolean;
  canSpeak: boolean;
  actionBusy: boolean;
  participation: ViewerParticipationView | null;
  hasConfirmedAttendee: boolean;
  confirmedEffectiveStatus: string;
  hasWaitlisted: boolean;
  waitlistEffectiveStatus: string;
  hasPendingAttendee: boolean;
  pendingEffectiveStatus: string;
  hasActiveSpeaker: boolean;
  lastClosedReg: RegistrationView | null;
  onDownloadIcs: () => void;
  onOpenApplyModal: (mode: 'apply' | 'waitlist') => void;
  onOpenCancelConfirm: () => void;
  onOpenParticipationCompare: () => void;
}

/** Renders the event detail sidebar with capacity stats, calendar export, and viewer participation actions. */
export function EventParticipationSidebar({
  event,
  user,
  locationPathWithSearch,
  canExportIcs,
  downloadingIcs,
  isPublished,
  cancelWindowClosed,
  withdrawWindowClosed,
  speakerQuotaFull,
  canAttend,
  canJoinWaitlist,
  canSpeak,
  actionBusy,
  participation,
  hasConfirmedAttendee,
  confirmedEffectiveStatus,
  hasWaitlisted,
  waitlistEffectiveStatus,
  hasPendingAttendee,
  pendingEffectiveStatus,
  hasActiveSpeaker,
  lastClosedReg,
  onDownloadIcs,
  onOpenApplyModal,
  onOpenCancelConfirm,
  onOpenParticipationCompare,
}: EventParticipationSidebarProps) {
  const { locale, t } = useI18n();
  const waitlistNotice = getWaitlistNotice(locale);
  const extraSlotNotice = getExtraSlotPendingNotice(locale);

  return (
    <aside className="flex flex-col gap-4">
      <Card>
        <h2 className="section-title">{t('pub.sidebar.heading')}</h2>

        <div className="flex flex-col gap-2 text-sm text-muted tabular-nums">
          <div className="flex items-center justify-between gap-2">
            <span className="flex items-center gap-2">
              <Users size={15} aria-hidden="true" />
              {t('pub.sidebar.seatsRemaining')}
            </span>
            <strong>
              {event.seats_remaining} / {event.capacity}
            </strong>
          </div>

          {event.registration_closes_at ? (
            <div className="flex items-center justify-between gap-2 text-xs text-subtle">
              <span>{t('pub.sidebar.regDeadline')}</span>
              <span>{formatEventDateTime(event.registration_closes_at)}</span>
            </div>
          ) : null}

          {event.cancellation_deadline ? (
            <div className="flex items-center justify-between gap-2 text-xs text-subtle">
              <span>{t('pub.sidebar.cancelDeadline')}</span>
              <span>{formatEventDateTime(event.cancellation_deadline)}</span>
            </div>
          ) : null}

          {event.speaker_application_window.enabled ? (
            <div className="flex items-center justify-between gap-2 text-xs text-subtle">
              <span>{t('pub.sidebar.speakerDeadline')}</span>
              <span>
                {event.speaker_application_window.closes_at
                  ? formatEventDateTime(event.speaker_application_window.closes_at)
                  : t('pub.sidebar.untilStart')}
              </span>
            </div>
          ) : null}
        </div>

        {canExportIcs ? (
          <div className="mt-4">
            <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}>
              <Calendar size={15} aria-hidden="true" />
              {t('pub.sidebar.addToCalendarIcs')}
            </Button>
          </div>
        ) : null}

        <hr className="divider" />

        {!user ? (
          isPublished ? (
            <div className="flex flex-col gap-2">
              <Link
                to="/login"
                state={{ from: locationPathWithSearch }}
                className="btn btn-primary"
              >
                {t('pub.sidebar.loginToRegister')}
              </Link>
              <p className="text-xs text-subtle m-0">
                {t('pub.sidebar.loginHint')}
              </p>
            </div>
          ) : (
            <p className="text-sm text-subtle m-0">{t('pub.sidebar.closedNotice')}</p>
          )
        ) : hasConfirmedAttendee ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={registrationStatusBadgeTone(confirmedEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(confirmedEffectiveStatus, 'registered')}
              </Badge>
              {confirmedEffectiveStatus !== 'registered' ? (
                <Badge tone="ink">{t('pub.sidebar.confirmedExtraBadge')}</Badge>
              ) : null}
            </div>
            <p className="text-xs text-subtle m-0">
              {t('pub.sidebar.singleRoleNote')}
            </p>
            {isPublished && !cancelWindowClosed ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                {t('pub.sidebar.cancelAttendeeBtn')}
              </Button>
            ) : (
              <span className="text-xs text-subtle">
                {t('pub.sidebar.cancelClosedHint')}
              </span>
            )}
            <Link to="/me/participations" className="btn btn-secondary">
              {t('pub.sidebar.viewTicketInMe')}
            </Link>
          </div>
        ) : hasWaitlisted ? (
          <div className="flex flex-col gap-3">
            <span role="status" aria-live="polite">
              <Badge tone={registrationStatusBadgeTone(waitlistEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(waitlistEffectiveStatus, 'waitlisted')}
                {waitlistEffectiveStatus === 'waitlisted' && participation?.waitlist_position
                  ? t('pub.sidebar.waitlistPosSuffix', { pos: participation.waitlist_position })
                  : ''}
              </Badge>
            </span>
            <p className="text-xs text-subtle m-0">
              {waitlistEffectiveStatus === 'waitlist_expired'
                ? t('pub.sidebar.waitlistExpiredHint')
                : waitlistEffectiveStatus === 'event_completed'
                  ? t('pub.sidebar.waitlistCompletedHint')
                  : waitlistEffectiveStatus === 'event_cancelled'
                    ? t('pub.sidebar.waitlistCancelledHint')
                    : waitlistNotice}
            </p>
            <Link to="/me/participations" className="btn btn-secondary">
              {t('pub.sidebar.viewInMe')}
            </Link>
            {isPublished && !withdrawWindowClosed && waitlistEffectiveStatus === 'waitlisted' ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                {t('pub.sidebar.leaveWaitlistBtn')}
              </Button>
            ) : null}
          </div>
        ) : hasPendingAttendee ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={registrationStatusBadgeTone(pendingEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(pendingEffectiveStatus, 'pending')}
              </Badge>
              {pendingEffectiveStatus === 'pending' &&
              Boolean(
                (
                  participation as
                    | (ViewerParticipationView & { has_targeted_extra_slot?: boolean })
                    | null
                )?.has_targeted_extra_slot,
              ) ? (
                <Badge tone="outline">{t('pub.sidebar.extraSlotPendingBadge')}</Badge>
              ) : null}
            </div>
            <p className="text-xs text-subtle m-0">
              {pendingEffectiveStatus === 'application_expired'
                ? t('pub.sidebar.appExpiredHint')
                : pendingEffectiveStatus === 'event_cancelled'
                  ? t('pub.sidebar.appCancelledHint')
                  : pendingEffectiveStatus === 'event_completed'
                    ? t('pub.sidebar.appCompletedHint')
                    : (
                          participation as
                            | (ViewerParticipationView & { has_targeted_extra_slot?: boolean })
                            | null
                        )?.has_targeted_extra_slot
                      ? extraSlotNotice
                      : t('pub.sidebar.pendingReviewHint')}
            </p>
            <Link to="/me/participations" className="btn btn-secondary">
              {t('pub.sidebar.viewMyAppsBtn')}
            </Link>
            {isPublished && !withdrawWindowClosed ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                {t('pub.sidebar.withdrawAppBtn')}
              </Button>
            ) : null}
            {event.speaker_application_window.enabled ? (
              <div className="flex flex-col gap-1 pt-2 border-top-hairline">
                <Button variant="outline" disabled>
                  <Mic size={15} aria-hidden="true" />
                  {t('pub.sidebar.applyToSpeakBtn')}
                </Button>
                <span className="text-xs text-subtle">
                  {t('pub.sidebar.pendingBlocksSpeakerHint')}
                </span>
              </div>
            ) : null}
          </div>
        ) : hasActiveSpeaker && participation ? (
          <div className="flex flex-col gap-3">
            <Badge tone={submissionStatusBadgeTone(participation.status)}>
              <Mic size={13} aria-hidden="true" />
              {t('pub.sidebar.speakerBadgePrefix', {
                status: submissionStatusLabel(participation.status),
              })}
            </Badge>
            <p className="text-xs text-subtle m-0">
              {t('pub.sidebar.speakerSubmittedNote')}
            </p>
            {participation.submission_id ? (
              <Link
                to={`/me/submissions/${participation.submission_id}`}
                className="btn btn-primary"
              >
                {t('pub.sidebar.manageSubmissionBtn')}
              </Link>
            ) : null}
          </div>
        ) : !isPublished ? (
          <p className="text-sm text-subtle m-0">{t('pub.sidebar.notOpenNote')}</p>
        ) : (
          <div className="flex flex-col gap-3">
            {lastClosedReg ? (
              <div className="flex flex-col gap-1">
                <div>
                  <Badge tone={registrationStatusBadgeTone(lastClosedReg.status)}>
                    {registrationStatusLabel(lastClosedReg.status, lastClosedReg.status)}
                  </Badge>
                </div>
                <p className="text-xs text-subtle m-0">
                  {lastClosedReg.status === 'rejected'
                    ? t('pub.sidebar.prevRejectedNote')
                    : t('pub.sidebar.prevClosedNote')}
                </p>
              </div>
            ) : null}

            {canAttend ? (
              <Button loading={actionBusy} onClick={() => onOpenApplyModal('apply')}>
                <Ticket size={15} aria-hidden="true" />
                {lastClosedReg ? t('pub.sidebar.reapplyBtn') : t('pub.sidebar.applyAttendeeBtn')}
              </Button>
            ) : canJoinWaitlist ? (
              <div className="flex flex-col gap-1">
                <Button loading={actionBusy} onClick={() => onOpenApplyModal('waitlist')}>
                  <Ticket size={15} aria-hidden="true" />
                  {t('pub.sidebar.joinWaitlistBtn')}
                </Button>
                <span className="text-xs text-subtle">{waitlistNotice}</span>
              </div>
            ) : (
              <Button disabled>
                {event.seats_remaining <= 0
                  ? t('pub.sidebar.eventFullBtn')
                  : t('pub.sidebar.regClosedBtn')}
              </Button>
            )}

            {event.speaker_application_window.enabled ? (
              canSpeak ? (
                <Link to={`/events/${event.id}/apply`} className="btn btn-outline">
                  <Mic size={15} aria-hidden="true" />
                  {t('pub.sidebar.applyToSpeakBtn')}
                </Link>
              ) : (
                <Button variant="outline" disabled>
                  {speakerQuotaFull
                    ? t('pub.sidebar.speakerFullBtn')
                    : t('pub.sidebar.speakerClosedBtn')}
                </Button>
              )
            ) : null}

            {canAttend && canSpeak ? (
              <button
                type="button"
                className="text-xs text-subtle btn-link-inline"
                onClick={onOpenParticipationCompare}
              >
                {t('pub.sidebar.compareRolesBtn')}
              </button>
            ) : null}
          </div>
        )}
      </Card>
    </aside>
  );
}
