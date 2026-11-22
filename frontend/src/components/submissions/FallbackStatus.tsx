import { Link } from 'react-router-dom';
import { useI18n } from '../../i18n/I18nContext';
import { Alert } from '../ui/Alert';
import type { AttendeeFallbackView } from '../../types/api';
import {
  fallbackOutcomeLabel,
  fallbackStatusLabel,
  formatEventDateTime,
} from '../../lib/format';

/**
 * v1.7 attendee fallback outcome of a speaker submission (D6, D16). `audience = 'owner'` links to
 * the resulting registration in "Tham gia của tôi"; `'admin'` links to the admin review page.
 */
export function FallbackStatus({
  fallback,
  audience,
}: {
  fallback: AttendeeFallbackView | undefined;
  audience: 'owner' | 'admin';
}) {
  const { t } = useI18n();

  if (!fallback || (!fallback.requested && fallback.intent_status === null)) {
    return null;
  }
  const effective = fallback.effective_status ?? fallback.intent_status;
  const label = fallbackStatusLabel(effective, fallback.activated_participation_status);
  const outcome = fallbackOutcomeLabel(fallback.outcome_reason);
  const tone =
    effective === 'unavailable'
      ? 'destructive'
      : effective === 'activated' && fallback.activated_participation_status === 'registered'
        ? 'success'
        : 'info';
  const registrationLink = fallback.activated_registration_id
    ? audience === 'owner'
      ? '/me/participations'
      : `/admin/registrations/${fallback.activated_registration_id}`
    : null;

  return (
    <section aria-labelledby="fallback-status-title" className="mt-4">
      <Alert tone={tone} title={t('me.submissions.fallback.title')}>
        <span id="fallback-status-title">
          <strong>{label}</strong>
        </span>
        {outcome ? <div className="mt-1">{outcome}</div> : null}
        {effective === 'requested' ? (
          <div className="text-xs mt-1">
            {t('me.submissions.fallback.requestedNote')}
          </div>
        ) : null}
        {fallback.activated_participation_status === 'waitlisted' ? (
          <div className="text-xs mt-1">{t('notices.waitlist')}</div>
        ) : null}
        {fallback.activated_participation_status === 'pending' ? (
          <div className="text-xs mt-1">{t('notices.promotion')}</div>
        ) : null}
        {fallback.reason ? (
          <div className="text-xs mt-2 pre-line">
            {t('me.submissions.fallback.reasonPrefix', { reason: fallback.reason })}
          </div>
        ) : null}
        {fallback.resolved_at ? (
          <div className="text-xs text-subtle mt-1">
            {t('me.submissions.fallback.updatedAt', {
              time: formatEventDateTime(fallback.resolved_at),
            })}
          </div>
        ) : null}
        {registrationLink ? (
          <div className="mt-2">
            <Link to={registrationLink} className="btn btn-secondary btn-sm">
              {audience === 'owner'
                ? t('me.submissions.fallback.ownerLinkBtn')
                : t('me.submissions.fallback.adminLinkBtn')}
            </Link>
          </div>
        ) : null}
      </Alert>
    </section>
  );
}
