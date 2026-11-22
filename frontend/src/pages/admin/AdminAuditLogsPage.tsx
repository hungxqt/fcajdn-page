import { useEffect, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { FilterX } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { getAdminAuditLogs } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  formatEventDateTime,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import { translate } from '../../i18n/localeStore';
import type { Locale } from '../../i18n/types';
import { vi } from '../../i18n/vi';
import type {
  AdminAuditAction,
  AdminAuditLogView,
  AdminAuditTargetType,
  ListResponse,
} from '../../types/api';

const ADMIN_AUDIT_ACTION_VALUES: ReadonlyArray<AdminAuditAction> = [
  'user.role_changed',
  'user.suspended',
  'user.reactivated',
  'user.verified_by_admin',
  'event.published',
  'event.cancelled',
  'event.draft_deleted',
  'waitlist.promoted',
  'policy.email_ownership_updated',
];

const UUID_REGEX = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function actionLabel(action: string, locale: Locale): string {
  if (Object.prototype.hasOwnProperty.call(vi.admin.auditLogs.actions, action)) {
    return translate(locale, `admin.auditLogs.actions.${action}`);
  }
  return action;
}

function actionBadgeTone(action: string): 'ink' | 'neutral' | 'outline' | 'destructive' {
  switch (action) {
    case 'user.suspended':
    case 'event.cancelled':
    case 'event.draft_deleted':
      return 'destructive';
    case 'event.published':
    case 'user.verified_by_admin':
    case 'user.reactivated':
      return 'ink';
    default:
      return 'neutral';
  }
}

function targetTypeLabel(targetType: string, locale: Locale): string {
  if (Object.prototype.hasOwnProperty.call(vi.admin.auditLogs.targetTypes, targetType)) {
    return translate(locale, `admin.auditLogs.targetTypes.${targetType}`);
  }
  return targetType;
}

function targetHref(type: AdminAuditTargetType, id: string): string | null {
  switch (type) {
    case 'user':
      return `/admin/users/${encodeURIComponent(id)}`;
    case 'event':
      return `/admin/events/${encodeURIComponent(id)}`;
    case 'registration':
      return `/admin/registrations/${encodeURIComponent(id)}`;
    case 'policy':
      return '/admin/settings';
    default:
      return null;
  }
}

function formatMetadataEntries(
  metadata: Record<string, unknown>,
  locale: Locale,
): Array<{ label: string; value: string }> {
  const entries: Array<{ label: string; value: string }> = [];
  for (const [key, val] of Object.entries(metadata)) {
    if (val === undefined || val === null) continue;
    if (key === 'from_role') {
      entries.push({ label: translate(locale, 'admin.auditLogs.metadataLabels.from_role'), value: String(val) });
    } else if (key === 'to_role') {
      entries.push({ label: translate(locale, 'admin.auditLogs.metadataLabels.to_role'), value: String(val) });
    } else if (key === 'reason') {
      entries.push({ label: translate(locale, 'admin.auditLogs.metadataLabels.reason'), value: String(val) });
    } else if (key === 'title') {
      entries.push({ label: translate(locale, 'admin.auditLogs.metadataLabels.title'), value: String(val) });
    } else if (key === 'verification_audit_id') {
      entries.push({
        label: translate(locale, 'admin.auditLogs.metadataLabels.verification_audit_id'),
        value: String(val),
      });
    } else if (key === 'event_pid') {
      entries.push({ label: translate(locale, 'admin.auditLogs.metadataLabels.event_pid'), value: String(val) });
    } else if (key === 'applicant_user_id') {
      entries.push({
        label: translate(locale, 'admin.auditLogs.metadataLabels.applicant_user_id'),
        value: String(val),
      });
    } else if (key === 'override_fifo') {
      entries.push({
        label: translate(locale, 'admin.auditLogs.metadataLabels.override_fifo'),
        value: val === true ? translate(locale, 'common.yes') : translate(locale, 'common.no'),
      });
    } else if (key === 'promoted_mode') {
      entries.push({
        label: translate(locale, 'admin.auditLogs.metadataLabels.promoted_mode'),
        value: String(val),
      });
    } else if (key === 'changes' && typeof val === 'object') {
      const changeMap = val as Record<string, { from?: boolean; to?: boolean }>;
      const onLabel = translate(locale, 'admin.auditLogs.metadataLabels.settingOn');
      const offLabel = translate(locale, 'admin.auditLogs.metadataLabels.settingOff');
      for (const [settingKey, diff] of Object.entries(changeMap)) {
        const settingName =
          settingKey === 'require_email_ownership_for_password_reset'
            ? translate(locale, 'admin.auditLogs.metadataLabels.settingPasswordReset')
            : settingKey === 'require_email_ownership_for_event_emails'
              ? translate(locale, 'admin.auditLogs.metadataLabels.settingEventEmails')
              : settingKey === 'require_mfa_for_admins'
                ? translate(locale, 'admin.auditLogs.metadataLabels.settingRequireMfaForAdmins')
                : settingKey;
        entries.push({
          label: settingName,
          value: `${diff?.from ? onLabel : offLabel} → ${diff?.to ? onLabel : offLabel}`,
        });
      }
    } else {
      entries.push({
        label: key,
        value: typeof val === 'object' ? JSON.stringify(val) : String(val),
      });
    }
  }
  return entries;
}

export function AdminAuditLogsPage() {
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminAuditLogs'));
  const [searchParams, setSearchParams] = useSearchParams();
  const actionParam = searchParams.get('action') || '';
  const targetTypeParam = searchParams.get('target_type') || '';
  const actorIdParam = searchParams.get('actor_id') || '';
  const targetIdParam = searchParams.get('target_id') || '';
  const fromParam = searchParams.get('from') || '';
  const toParam = searchParams.get('to') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [actorInput, setActorInput] = useState(actorIdParam);
  const [targetInput, setTargetInput] = useState(targetIdParam);
  const [fromInput, setFromInput] = useState(() =>
    fromParam ? toDatetimeLocalValue(fromParam, DEFAULT_DISPLAY_TIME_ZONE) : '',
  );
  const [toInput, setToInput] = useState(() =>
    toParam ? toDatetimeLocalValue(toParam, DEFAULT_DISPLAY_TIME_ZONE) : '',
  );

  const [result, setResult] = useState<ListResponse<AdminAuditLogView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const nextActor = actorInput.trim();
      const nextTarget = targetInput.trim();
      const shouldUpdateActor =
        nextActor !== actorIdParam && (nextActor === '' || UUID_REGEX.test(nextActor));
      const shouldUpdateTarget =
        nextTarget !== targetIdParam && (nextTarget === '' || UUID_REGEX.test(nextTarget));
      if (!shouldUpdateActor && !shouldUpdateTarget) return;

      const next = new URLSearchParams(searchParams);
      if (shouldUpdateActor) {
        if (nextActor) next.set('actor_id', nextActor);
        else next.delete('actor_id');
      }
      if (shouldUpdateTarget) {
        if (nextTarget) next.set('target_id', nextTarget);
        else next.delete('target_id');
      }
      next.set('page', '1');
      setSearchParams(next, { replace: true });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [actorInput, targetInput, actorIdParam, targetIdParam, searchParams, setSearchParams]);

  useEffect(() => {
    const controller = new AbortController();

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return getAdminAuditLogs(
          {
            action: actionParam || undefined,
            target_type: targetTypeParam || undefined,
            actor_id: actorIdParam || undefined,
            target_id: targetIdParam || undefined,
            from: fromParam || undefined,
            to: toParam || undefined,
            page,
            page_size: 25,
          },
          controller.signal,
        );
      })
      .then((res) => {
        if (res && !controller.signal.aborted) {
          setResult(res);
        }
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setErrorMsg(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });

    return () => controller.abort();
  }, [actionParam, targetTypeParam, actorIdParam, targetIdParam, fromParam, toParam, page]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.set('page', '1');
    setSearchParams(next);
  };

  const handleDateChange = (key: 'from' | 'to', localValue: string) => {
    if (key === 'from') setFromInput(localValue);
    else setToInput(localValue);

    if (!localValue) {
      updateParam(key, '');
      return;
    }
    const iso = toIsoUtcOrNull(localValue, DEFAULT_DISPLAY_TIME_ZONE);
    if (iso) {
      updateParam(key, iso);
    }
  };

  const handleApplyFormSubmit = (e: FormEvent) => {
    e.preventDefault();
    const next = new URLSearchParams(searchParams);
    const cleanActor = actorInput.trim();
    const cleanTarget = targetInput.trim();

    if (cleanActor) next.set('actor_id', cleanActor);
    else next.delete('actor_id');

    if (cleanTarget) next.set('target_id', cleanTarget);
    else next.delete('target_id');

    if (fromInput) {
      const fromIso = toIsoUtcOrNull(fromInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (fromIso) next.set('from', fromIso);
    } else {
      next.delete('from');
    }

    if (toInput) {
      const toIso = toIsoUtcOrNull(toInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (toIso) next.set('to', toIso);
    } else {
      next.delete('to');
    }

    next.set('page', '1');
    setSearchParams(next);
  };

  const handleClearFilters = () => {
    setActorInput('');
    setTargetInput('');
    setFromInput('');
    setToInput('');
    setSearchParams({});
  };

  const hasFilters = Boolean(
    actionParam || targetTypeParam || actorIdParam || targetIdParam || fromParam || toParam,
  );

  return (
    <div className="flex flex-col gap-5">
      <div className="page-header mb-0">
        <div>
          <h1 className="page-title">{t('admin.auditLogs.pageTitle')}</h1>
          <p className="page-subtitle">{t('admin.auditLogs.subtitleExact')}</p>
        </div>
        {result ? (
          <div className="text-sm text-muted tabular-nums" aria-live="polite">
            {t('admin.auditLogs.totalPrefix')}{' '}
            <strong className="text-primary">{result.meta.total_items}</strong>{' '}
            {t('admin.auditLogs.totalSuffix')}
          </div>
        ) : null}
      </div>

      <Card compact>
        <div role="search">
          <form className="flex flex-col gap-3" onSubmit={handleApplyFormSubmit}>
            <div className="filter-grid-compact">
              <div className="field">
                <label className="field-label" htmlFor="audit-filter-action">
                  {t('admin.auditLogs.filters.actionLabel')}
                </label>
                <select
                  id="audit-filter-action"
                  aria-label={t('admin.auditLogs.filters.actionAria')}
                  className="select"
                  value={actionParam}
                  onChange={(e) => updateParam('action', e.target.value)}
                >
                  <option value="">{t('admin.auditLogs.filters.actionAll')}</option>
                  {ADMIN_AUDIT_ACTION_VALUES.map((val) => (
                    <option key={val} value={val}>
                      {actionLabel(val, locale)}
                    </option>
                  ))}
                </select>
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-target-type">
                  {t('admin.auditLogs.filters.targetTypeLabel')}
                </label>
                <select
                  id="audit-filter-target-type"
                  aria-label={t('admin.auditLogs.filters.targetTypeAria')}
                  className="select"
                  value={targetTypeParam}
                  onChange={(e) => updateParam('target_type', e.target.value)}
                >
                  <option value="">{t('admin.auditLogs.filters.targetAll')}</option>
                  <option value="user">{t('admin.auditLogs.targetTypes.user')}</option>
                  <option value="event">{t('admin.auditLogs.targetTypes.event')}</option>
                  <option value="registration">{t('admin.auditLogs.targetTypes.registration')}</option>
                  <option value="policy">{t('admin.auditLogs.targetTypes.policy')}</option>
                </select>
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-actor-id">
                  {t('admin.auditLogs.filters.actorIdLabel')}
                </label>
                <input
                  id="audit-filter-actor-id"
                  type="text"
                  aria-label={t('admin.auditLogs.filters.actorIdAria')}
                  className="input font-mono"
                  autoCorrect="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  placeholder={t('admin.auditLogs.filters.actorIdPlaceholder')}
                  value={actorInput}
                  onChange={(e) => setActorInput(e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-target-id">
                  {t('admin.auditLogs.filters.targetIdLabel')}
                </label>
                <input
                  id="audit-filter-target-id"
                  type="text"
                  aria-label={t('admin.auditLogs.filters.targetIdAria')}
                  className="input font-mono"
                  autoCorrect="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  placeholder={t('admin.auditLogs.filters.targetIdPlaceholder')}
                  value={targetInput}
                  onChange={(e) => setTargetInput(e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-from">
                  {t('admin.auditLogs.filters.fromLabel')}
                </label>
                <input
                  id="audit-filter-from"
                  type="datetime-local"
                  step="any"
                  aria-label={t('admin.auditLogs.filters.fromLabel')}
                  className="input"
                  value={fromInput}
                  onChange={(e) => handleDateChange('from', e.target.value)}
                />
              </div>

              <div className="field">
                <label className="field-label" htmlFor="audit-filter-to">
                  {t('admin.auditLogs.filters.toLabel')}
                </label>
                <input
                  id="audit-filter-to"
                  type="datetime-local"
                  step="any"
                  aria-label={t('admin.auditLogs.filters.toLabel')}
                  className="input"
                  value={toInput}
                  onChange={(e) => handleDateChange('to', e.target.value)}
                />
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 flex-wrap">
              {hasFilters || actorInput || targetInput || fromInput || toInput ? (
                <Button type="button" variant="secondary" size="sm" onClick={handleClearFilters}>
                  <FilterX size={14} aria-hidden="true" />
                  {t('admin.auditLogs.filters.resetBtn')}
                </Button>
              ) : null}
              <Button type="submit" variant="outline" size="sm">
                {t('admin.auditLogs.filters.applyBtn')}
              </Button>
            </div>
          </form>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label={t('admin.auditLogs.loading')} />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={t('admin.auditLogs.emptyTitleExact')}
          description={
            hasFilters
              ? t('admin.auditLogs.emptyDescFiltered')
              : t('admin.auditLogs.emptyDescInitial')
          }
          action={
            hasFilters ? (
              <Button variant="outline" onClick={handleClearFilters}>
                {t('admin.auditLogs.filters.resetBtn')}
              </Button>
            ) : undefined
          }
        />
      ) : (
        <>
          <div
            className="table-wrap"
            tabIndex={0}
            role="region"
            aria-label={t('tables.regions.adminAuditLogs')}
          >
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.time')}</th>
                  <th scope="col">{t('tables.cols.admin')}</th>
                  <th scope="col">{t('tables.cols.action')}</th>
                  <th scope="col">{t('tables.cols.target')}</th>
                  <th scope="col">{t('tables.cols.details')}</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((row) => {
                  const linkTo = row.target.exists
                    ? targetHref(row.target.type, row.target.id)
                    : null;
                  const metaEntries = formatMetadataEntries(row.metadata, locale);
                  const isOverrideFifo = row.metadata?.override_fifo === true;

                  return (
                    <tr key={row.id}>
                      <td data-label={t('tables.cols.time')} className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(row.created_at, locale)}
                      </td>
                      <td data-label={t('tables.cols.admin')}>
                        <Link
                          to={`/admin/users/${encodeURIComponent(row.actor.id)}`}
                          className="font-medium link-underline"
                        >
                          {row.actor.name}
                        </Link>
                        <div className="text-xs text-subtle font-mono">
                          {row.actor.id.slice(0, 8)}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.action')}>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={actionBadgeTone(row.action)}>
                            {actionLabel(row.action, locale)}
                          </Badge>
                          {isOverrideFifo ? (
                            <Badge tone="outline" className="badge-warning">
                              {t('admin.auditLogs.overrideFifoBadge')}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.target')}>
                        <div className="text-xs text-subtle">
                          {targetTypeLabel(row.target.type, locale)}
                        </div>
                        {linkTo ? (
                          <Link to={linkTo} className="font-medium link-underline">
                            {row.target.display_name}
                          </Link>
                        ) : (
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="font-medium">{row.target.display_name}</span>
                            {!row.target.exists ? (
                              <Badge tone="outline">{t('admin.auditLogs.deletedDraftBadge')}</Badge>
                            ) : null}
                          </div>
                        )}
                      </td>
                      <td data-label={t('tables.cols.details')} className="cell-max-280">
                        {metaEntries.length > 0 ? (
                          <ul className="audit-meta-list">
                            {metaEntries.map((entry, idx) => (
                              <li key={`${row.id}-m-${idx}`}>
                                <span className="text-subtle">{entry.label}:</span>{' '}
                                <span className="pre-wrap-break">{entry.value}</span>
                              </li>
                            ))}
                          </ul>
                        ) : (
                          <span className="text-xs text-subtle">—</span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={(p) => updateParam('page', String(p))} />
        </>
      )}
    </div>
  );
}
