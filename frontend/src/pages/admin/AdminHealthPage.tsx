import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2, RotateCw } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { getAdminOpsHealth } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n, type MessageKey } from '../../i18n/I18nContext';
import { translate } from '../../i18n/localeStore';
import type { Locale } from '../../i18n/types';
import { vi } from '../../i18n/vi';
import type { AdminOpsHealthView } from '../../types/api';

interface BreachMeta {
  title: string;
  description: string;
  linkTo: string;
  linkLabel: string;
}

const BREACH_LINKS: Record<string, string> = {
  outbox_failed_gt_0: '/admin/notifications',
  outbox_oldest_unfinished_age_gt_threshold: '/admin/notifications',
  outbox_expired_leases_5m_gt_0: '/admin/notifications',
  email_failed_1h_gt_5pct: '/admin/notifications?status=failed',
  email_pending_stale_1h_gt_0: '/admin/notifications?status=pending',
  email_expired_leases_5m_gt_0: '/admin/notifications?status=sending',
  queue_backlog_5m_gt_0: '/admin/notifications',
  queue_failed_1h_gt_0: '/admin/notifications?status=failed',
  queue_table_missing: '/admin/events',
  registration_counter_drift_gt_0: '/admin/events',
  approved_speaker_count_drift_gt_0: '/admin/review',
  published_without_outbox_gt_0: '/admin/events',
  attendee_without_application_gt_0: '/admin/registrations',
  attendee_decision_mismatch_gt_0: '/admin/registrations',
  attendee_self_review_gt_0: '/admin/audit-logs',
  active_participation_duplicates_gt_0: '/admin/registrations',
  waitlisted_with_active_conflict_gt_0: '/admin/waitlist',
  waitlisted_without_application_gt_0: '/admin/waitlist',
  orphan_requested_fallbacks_gt_0: '/admin/review',
  activated_fallback_mismatch_gt_0: '/admin/registrations',
  submission_files_stale_pending_gt_0: '/admin/review',
  submission_files_unpurged_24h_gt_0: '/admin/review',
  avatars_stale_pending_gt_0: '/admin/users',
  avatars_retired_unpurged_24h_gt_0: '/admin/users',
  event_banners_stale_pending_gt_0: '/admin/events',
  event_banners_retired_unpurged_24h_gt_0: '/admin/events',
};

function describeBreach(code: string, locale: Locale): BreachMeta {
  if (Object.prototype.hasOwnProperty.call(vi.admin.health.breaches, code) && BREACH_LINKS[code]) {
    return {
      title: translate(locale, `admin.health.breaches.${code}.title`),
      description: translate(locale, `admin.health.breaches.${code}.description`),
      linkTo: BREACH_LINKS[code],
      linkLabel: translate(locale, `admin.health.breaches.${code}.linkLabel`),
    };
  }
  return {
    title: translate(locale, 'admin.health.defaultBreachTitle', { code }),
    description: translate(locale, 'admin.health.defaultBreachDesc'),
    linkTo: '/admin/notifications',
    linkLabel: translate(locale, 'admin.health.defaultBreachLink'),
  };
}

function formatAgeSeconds(secs: number, t: (key: MessageKey, params?: Record<string, string | number>) => string): string {
  if (!Number.isFinite(secs) || secs <= 0) return t('admin.health.age.zeroSeconds');
  if (secs < 60) return t('admin.health.age.seconds', { n: Math.round(secs) });
  const mins = Math.floor(secs / 60);
  if (mins < 60) return t('admin.health.age.minutes', { n: mins });
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0
    ? t('admin.health.age.hoursMinutes', { h: hours, m: remMins })
    : t('admin.health.age.hours', { h: hours });
}

export function AdminHealthPage() {
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminHealth'));
  const [data, setData] = useState<AdminOpsHealthView | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const activeControllerRef = useRef<AbortController | null>(null);

  const loadHealth = useCallback(async (externalSignal?: AbortSignal, isManualRefresh = false) => {
    activeControllerRef.current?.abort();
    const controller = new AbortController();
    activeControllerRef.current = controller;

    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener('abort', onExternalAbort, { once: true });

    const reqId = ++reqSeqRef.current;

    try {
      await Promise.resolve();
      if (controller.signal.aborted || reqId !== reqSeqRef.current) return;

      if (isManualRefresh) {
        setRefreshing(true);
      } else {
        setLoading(true);
      }
      setErrorMsg(null);

      const res = await getAdminOpsHealth(controller.signal);
      if (controller.signal.aborted || reqId !== reqSeqRef.current) {
        return;
      }
      setData(res);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (controller.signal.aborted || reqId !== reqSeqRef.current) {
        return;
      }
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      externalSignal?.removeEventListener('abort', onExternalAbort);
      if (!controller.signal.aborted && reqId === reqSeqRef.current) {
        setLoading(false);
        setRefreshing(false);
      }
      if (activeControllerRef.current === controller) {
        activeControllerRef.current = null;
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadHealth(controller.signal, false);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadHealth]);

  if (loading && !data) {
    return <LoadingState label={t('admin.health.loading')} />;
  }

  if (!data) {
    return (
      <div className="flex flex-col gap-5">
        <div className="page-header mb-0">
          <div>
            <h1 className="page-title">{t('admin.health.pageTitle')}</h1>
            <p className="page-subtitle">{t('admin.health.headerSubtitleError')}</p>
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void loadHealth(undefined, true)}
          >
            <RotateCw size={14} aria-hidden="true" />
            {t('admin.health.refreshShortBtn')}
          </Button>
        </div>
        <Alert
          tone="destructive"
          title={t('admin.health.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadHealth(undefined, true)}>
              {t('common.retry')}
            </Button>
          }
        >
          {errorMsg ?? t('admin.health.loadErrorFallback')}
        </Alert>
      </div>
    );
  }

  const hardInvariants: Array<{ key: string; label: string; value: number }> = [
    {
      key: 'registration_counter_drift',
      label: t('admin.health.invariantsSection.labels.registration_counter_drift'),
      value: data.invariants.registration_counter_drift,
    },
    {
      key: 'approved_speaker_count_drift',
      label: t('admin.health.invariantsSection.labels.approved_speaker_count_drift'),
      value: data.invariants.approved_speaker_count_drift,
    },
    {
      key: 'published_without_outbox',
      label: t('admin.health.invariantsSection.labels.published_without_outbox'),
      value: data.invariants.published_without_outbox,
    },
    {
      key: 'attendee_without_application',
      label: t('admin.health.invariantsSection.labels.attendee_without_application'),
      value: data.invariants.attendee_without_application,
    },
    {
      key: 'attendee_decision_mismatch',
      label: t('admin.health.invariantsSection.labels.attendee_decision_mismatch'),
      value: data.invariants.attendee_decision_mismatch,
    },
    {
      key: 'attendee_self_review',
      label: t('admin.health.invariantsSection.labels.attendee_self_review'),
      value: data.invariants.attendee_self_review,
    },
    {
      key: 'active_participation_duplicates',
      label: t('admin.health.invariantsSection.labels.active_participation_duplicates'),
      value: data.invariants.active_participation_duplicates,
    },
    {
      key: 'waitlisted_with_active_conflict',
      label: t('admin.health.invariantsSection.labels.waitlisted_with_active_conflict'),
      value: data.invariants.waitlisted_with_active_conflict,
    },
    {
      key: 'waitlisted_without_application',
      label: t('admin.health.invariantsSection.labels.waitlisted_without_application'),
      value: data.invariants.waitlisted_without_application,
    },
    {
      key: 'orphan_requested_fallbacks',
      label: t('admin.health.invariantsSection.labels.orphan_requested_fallbacks'),
      value: data.invariants.orphan_requested_fallbacks,
    },
    {
      key: 'activated_fallback_mismatch',
      label: t('admin.health.invariantsSection.labels.activated_fallback_mismatch'),
      value: data.invariants.activated_fallback_mismatch,
    },
  ];

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('admin.health.pageTitle')}</h1>
          <p className="page-subtitle tabular-nums">
            {t('admin.health.lastCheckedPrefix')}{' '}
            <strong>{formatEventDateTime(data.generated_at, locale)}</strong>
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          loading={refreshing}
          disabled={refreshing}
          onClick={() => void loadHealth(undefined, true)}
        >
          <RotateCw size={14} aria-hidden="true" />
          {t('admin.health.refreshShortBtn')}
        </Button>
      </div>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      <Alert
        tone={data.healthy ? 'success' : 'destructive'}
        title={
          data.healthy
            ? t('admin.health.healthyTitle')
            : t('admin.health.degradedTitle', { count: data.breaches.length })
        }
      >
        {data.healthy ? t('admin.health.healthyDesc') : t('admin.health.degradedDesc')}
      </Alert>

      {data.breaches.length > 0 ? (
        <div className="flex flex-col gap-3">
          {data.breaches.map((breachCode) => {
            const meta = describeBreach(breachCode, locale);
            return (
              <Alert
                key={breachCode}
                tone="destructive"
                title={meta.title}
                action={
                  <Link to={meta.linkTo} className="btn btn-outline btn-sm">
                    {meta.linkLabel}
                  </Link>
                }
              >
                <div>{meta.description}</div>
                <div className="text-xs font-mono mt-1">
                  {t('admin.health.breachCodeLabel', { code: breachCode })}
                </div>
              </Alert>
            );
          })}
        </div>
      ) : null}

      {data.invariants.waitlist_promotion_stall > 0 ? (
        <Alert
          tone="warning"
          title={t('admin.health.advisoryTitle', {
            count: data.invariants.waitlist_promotion_stall,
          })}
          action={
            <Link to="/admin/waitlist" className="btn btn-outline btn-sm">
              {t('admin.health.advisoryBtn')}
            </Link>
          }
        >
          {t('admin.health.advisoryDesc')}
        </Alert>
      ) : null}

      <div className="grid-2">
        <Card>
          <h2 className="section-title">{t('admin.health.cards.outboxTitle')}</h2>
          <div className="capacity-ledger-box tabular-nums">
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.pending')}</span>
              <strong>{data.outbox.pending}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.processing')}</span>
              <strong>{data.outbox.processing}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.failed')}</span>
              <strong className={data.outbox.failed > 0 ? 'text-destructive' : undefined}>
                {data.outbox.failed}
              </strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.oldestUnfinished')}</span>
              <strong>{formatAgeSeconds(data.outbox.oldest_unfinished_age_secs, t)}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.expiredLeases5m')}</span>
              <strong>{data.outbox.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="section-title">{t('admin.health.cards.emailTitle')}</h2>
          <div className="capacity-ledger-box tabular-nums">
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.pending')}</span>
              <strong>{data.email_notifications.pending}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.sending')}</span>
              <strong>{data.email_notifications.sending}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.sent1h')}</span>
              <strong>{data.email_notifications.sent_1h}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.failed1h')}</span>
              <strong
                className={data.email_notifications.failed_1h > 0 ? 'text-destructive' : undefined}
              >
                {data.email_notifications.failed_1h}
              </strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.pendingStale1h')}</span>
              <strong>{data.email_notifications.pending_stale_1h}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.expiredLeases5m')}</span>
              <strong>{data.email_notifications.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="section-title">{t('admin.health.cards.queueTitle')}</h2>
          <div className="capacity-ledger-box tabular-nums">
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.queued')}</span>
              <strong>{data.queue.queued}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.backlog5m')}</span>
              <strong className={data.queue.backlog_5m > 0 ? 'text-destructive' : undefined}>
                {data.queue.backlog_5m}
              </strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.failed1h')}</span>
              <strong>{data.queue.failed_1h}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.failedTotal')}</span>
              <strong>{data.queue.failed_total}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.queueTableStatus')}</span>
              <strong>
                {data.queue.table_missing
                  ? t('admin.health.cards.queueTableMissing')
                  : t('admin.health.cards.queueTableReady')}
              </strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="section-title">{t('admin.health.cards.storageTitle')}</h2>
          <div className="capacity-ledger-box tabular-nums">
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.pendingApps')}</span>
              <strong>{data.invariants.pending_application_count}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.oldestPendingApp')}</span>
              <strong>{formatAgeSeconds(data.invariants.pending_oldest_age_secs, t)}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.slidesStalePending')}</span>
              <strong>{data.storage_cleanup.submission_files_stale_pending}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.slidesUnpurged')}</span>
              <strong>
                {data.storage_cleanup.submission_files_unpurged_1h} /{' '}
                {data.storage_cleanup.submission_files_unpurged_24h}
              </strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.avatarsStalePending')}</span>
              <strong>{data.storage_cleanup.avatars_stale_pending}</strong>
            </div>
            <div className="capacity-metric-row">
              <span className="text-muted">{t('admin.health.cards.avatarsUnpurged')}</span>
              <strong>
                {data.storage_cleanup.avatars_retired_unpurged_1h} /{' '}
                {data.storage_cleanup.avatars_retired_unpurged_24h}
              </strong>
            </div>
            {data.storage_cleanup.event_banners_stale_pending !== undefined ||
            data.storage_cleanup.event_banners_retired_unpurged_24h !== undefined ? (
              <div className="capacity-metric-row">
                <span className="text-muted">{t('admin.health.cards.bannersPendingOrUnpurged')}</span>
                <strong>
                  {data.storage_cleanup.event_banners_stale_pending ?? 0} /{' '}
                  {data.storage_cleanup.event_banners_retired_unpurged_24h ?? 0}
                </strong>
              </div>
            ) : null}
          </div>
        </Card>
      </div>

      <Card>
        <h2 className="section-title">{t('admin.health.invariantsSection.title')}</h2>
        <div className="invariant-grid tabular-nums">
          {hardInvariants.map((item) => (
            <div key={item.key} className="invariant-row">
              <span className="text-sm font-medium">{item.label}</span>
              {item.value === 0 ? (
                <Badge tone="ink">
                  <CheckCircle2 size={12} aria-hidden="true" />
                  {t('admin.health.invariantsSection.passBadge')}
                </Badge>
              ) : (
                <Badge tone="destructive">
                  <AlertTriangle size={12} aria-hidden="true" />
                  {t('admin.health.invariantsSection.driftBadge', { value: item.value })}
                </Badge>
              )}
            </div>
          ))}
          <div className="invariant-row">
            <span className="text-sm font-medium">
              {t('admin.health.invariantsSection.waitlistStallAdvisory')}
            </span>
            {data.invariants.waitlist_promotion_stall === 0 ? (
              <Badge tone="ink">
                <CheckCircle2 size={12} aria-hidden="true" />
                {t('admin.health.invariantsSection.passBadge')}
              </Badge>
            ) : (
              <Badge tone="outline" className="badge-warning">
                <AlertTriangle size={12} aria-hidden="true" />
                {t('admin.health.invariantsSection.warnBadge', {
                  value: data.invariants.waitlist_promotion_stall,
                })}
              </Badge>
            )}
          </div>
        </div>
      </Card>
    </div>
  );
}
