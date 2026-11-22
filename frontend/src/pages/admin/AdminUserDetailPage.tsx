import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  CheckCircle2,
  Lock,
  MailCheck,
  MailPlus,
  MailQuestion,
  ScrollText,
  ShieldAlert,
  ShieldCheck,
  UserX,
} from 'lucide-react';
import { ManualEmailModal } from '../../components/admin/ManualEmailModal';
import {
  UserAttendanceHistoryCard,
  UserParticipationSummary,
} from '../../components/admin/UserParticipationSummary';
import { UserRoleStatusCard } from '../../components/admin/UserRoleStatusCard';
import { UserVerificationSection } from '../../components/admin/UserVerificationSection';
import { VerifyAccountModal } from '../../components/admin/VerifyAccountModal';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import {
  getVerificationMethod,
  getVerificationTimestamp,
  isAccountVerified,
  validateVerifyReason,
} from '../../lib/accountVerification';
import { ApiError, apiFetch, getAdminEmailOwnershipSettings } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { countChars } from '../../lib/validation';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  AdminUserView,
  AdminVerifyAccountResult,
  UserRole,
} from '../../types/api';

export function AdminUserDetailPage() {
  const { userId } = useParams<{ userId: string }>();
  const { locale, t } = useI18n();
  const { user: currentUser, refreshUser } = useAuth();

  const [detail, setDetail] = useState<AdminUserDetailView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  useDocumentTitle(
    detail
      ? t('routes.adminUserDetailPrefix', { name: detail.name })
      : t('admin.users.detail.titleFallback'),
  );

  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [roleBusy, setRoleBusy] = useState(false);

  const [verifyOpen, setVerifyOpen] = useState(false);
  const [verifyReason, setVerifyReason] = useState('');
  const [verifyReasonError, setVerifyReasonError] = useState<string | null>(null);
  const [verifySubmitError, setVerifySubmitError] = useState<string | null>(null);
  const [verifyBusy, setVerifyBusy] = useState(false);

  const [suspendOpen, setSuspendOpen] = useState(false);
  const [suspendReason, setSuspendReason] = useState('');
  const [suspendReasonError, setSuspendReasonError] = useState<string | null>(null);
  const [statusBusy, setStatusBusy] = useState(false);
  const [manualEmailOpen, setManualEmailOpen] = useState(false);

  const [policySettings, setPolicySettings] = useState<AdminEmailOwnershipSettingsView | null>(
    null,
  );
  const [policyError, setPolicyError] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const verifyTriggerRef = useRef<HTMLButtonElement | null>(null);

  const loadDetail = useCallback(
    async (signal?: AbortSignal) => {
      if (!userId) return;
      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      setLoading(true);
      setLoadError(null);
      try {
        const res = await apiFetch<AdminUserDetailView>(
          `/api/v1/admin/users/${encodeURIComponent(userId)}`,
          { signal },
        );
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setDetail(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [userId],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadDetail(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadDetail]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      try {
        const res = await getAdminEmailOwnershipSettings(controller.signal);
        if (!controller.signal.aborted) {
          setPolicySettings(res);
          setPolicyError(null);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setPolicyError(getFriendlyErrorMessage(err));
        }
      }
    });
    return () => controller.abort();
  }, []);

  const handleRoleChange = async (nextRole: UserRole) => {
    if (!detail || detail.role === nextRole) return;
    setRoleBusy(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/role`,
        {
          method: 'PATCH',
          body: { role: nextRole },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(
        t('admin.users.detail.roleChangedMsg', {
          name: updated.name,
          role:
            updated.role === 'admin'
              ? t('admin.users.list.compactRoleAdmin')
              : t('admin.users.list.compactRoleUser'),
        }),
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setRoleBusy(false);
    }
  };

  const openVerifyModal = (trigger: HTMLButtonElement | null) => {
    verifyTriggerRef.current = trigger;
    setVerifyReason('');
    setVerifyReasonError(null);
    setVerifySubmitError(null);
    setVerifyOpen(true);
  };

  const closeVerifyModal = () => {
    if (verifyBusy) return;
    setVerifyOpen(false);
    window.setTimeout(() => {
      if (verifyTriggerRef.current?.isConnected) {
        verifyTriggerRef.current.focus();
      } else {
        headingRef.current?.focus();
      }
    }, 0);
  };

  const handleConfirmVerify = async () => {
    if (!detail) return;
    const validationErr = validateVerifyReason(verifyReason);
    if (validationErr) {
      setVerifyReasonError(validationErr);
      return;
    }

    setVerifyReasonError(null);
    setVerifySubmitError(null);
    setActionError(null);
    setActionSuccess(null);
    setVerifyBusy(true);

    const trimmedReason = verifyReason.trim();
    try {
      const result = await apiFetch<AdminVerifyAccountResult>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/verify-account`,
        {
          method: 'POST',
          body: {
            confirm: true,
            ...(trimmedReason ? { reason: trimmedReason } : {}),
          },
          retryOnTransient: true,
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) =>
        prev
          ? {
              ...prev,
              ...result,
              verification_audit: result.verification_audit ?? prev.verification_audit ?? null,
            }
          : null,
      );
      setVerifyOpen(false);
      setActionSuccess(
        t('admin.users.detail.verifiedSuccessMsg', { name: result.name, email: result.email }),
      );
      window.setTimeout(() => {
        headingRef.current?.focus();
      }, 0);
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) {
        setVerifyOpen(false);
        setActionError(getFriendlyErrorMessage(err, locale));
        await refreshUser?.().catch(() => {});
        void loadDetail();
        window.setTimeout(() => {
          headingRef.current?.focus();
        }, 0);
        return;
      }
      const fieldErrors = extractFieldErrors(err, locale);
      if (fieldErrors.reason) {
        setVerifyReasonError(fieldErrors.reason);
      }
      setVerifySubmitError(getFriendlyErrorMessage(err, locale));
    } finally {
      setVerifyBusy(false);
    }
  };

  const handleSuspend = async () => {
    if (!detail) return;
    const trimmed = suspendReason.trim();
    if (!trimmed) {
      setSuspendReasonError(t('admin.users.detail.suspendReasonRequired'));
      return;
    }
    if (suspendReason.includes('\0')) {
      setSuspendReasonError(t('admin.users.detail.suspendReasonNullChar'));
      return;
    }
    if (countChars(trimmed) > 1000) {
      setSuspendReasonError(t('admin.users.detail.suspendReasonMax'));
      return;
    }

    setSuspendReasonError(null);
    setActionError(null);
    setActionSuccess(null);
    setStatusBusy(true);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/suspend`,
        {
          method: 'POST',
          body: { reason: trimmed },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setSuspendOpen(false);
      setSuspendReason('');
      setActionSuccess(t('admin.users.detail.suspendSuccess', { name: updated.name }));
    } catch (err) {
      setSuspendReasonError(getFriendlyErrorMessage(err, locale));
    } finally {
      setStatusBusy(false);
    }
  };

  const handleReactivate = async () => {
    if (!detail) return;
    setActionError(null);
    setActionSuccess(null);
    setStatusBusy(true);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/reactivate`,
        {
          method: 'POST',
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(t('admin.users.detail.reactivateSuccess', { name: updated.name }));
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setStatusBusy(false);
    }
  };

  if (loading && !detail) {
    return <LoadingState label={t('admin.users.detail.loadingExact')} />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/users" className="btn btn-outline btn-sm w-fit">
          <ArrowLeft size={14} aria-hidden="true" />
          <span>{t('admin.users.detail.backLongLink')}</span>
        </Link>
        <Alert
          tone="destructive"
          title={t('admin.users.detail.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadDetail()}>
              {t('common.retry')}
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!detail) {
    return <EmptyState title={t('admin.users.detail.notFoundTitle')} />;
  }

  const isSelf = currentUser?.id === detail.id;
  const isDeactivated = detail.status === 'deactivated';
  const isViewerActiveAdmin =
    currentUser?.role === 'admin' &&
    currentUser.status !== 'suspended' &&
    currentUser.status !== 'deactivated';
  const verified = isAccountVerified(detail);
  const verificationMethod = getVerificationMethod(detail);
  const verifiedAt = getVerificationTimestamp(detail);
  const ownershipProven = detail.email_ownership?.status === 'proven';
  const canVerifyManually = !verified && isViewerActiveAdmin && !isSelf && !isDeactivated;
  const canChangeStatus = !isSelf && !isDeactivated && detail.role !== 'admin';

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link to="/admin/users" className="btn btn-outline btn-sm">
          <ArrowLeft size={14} aria-hidden="true" />
          <span>{t('admin.users.detail.backLongLink')}</span>
        </Link>
        <div className="flex flex-wrap items-center gap-2">
          <Link
            to={`/admin/audit-logs?target_type=user&target_id=${encodeURIComponent(detail.id)}`}
            className="btn btn-outline btn-sm"
          >
            <ScrollText size={14} aria-hidden="true" />
            <span>{t('admin.users.detail.auditLogsBtn')}</span>
          </Link>
          <Button
            variant="outline"
            size="sm"
            onClick={() => setManualEmailOpen(true)}
          >
            <MailPlus size={14} aria-hidden="true" />
            <span>{t('admin.users.detail.manualEmailBtn')}</span>
          </Button>
          {canVerifyManually ? (
            <Button
              variant="primary"
              size="sm"
              onClick={(e) => openVerifyModal(e.currentTarget)}
            >
              <ShieldCheck size={15} aria-hidden="true" />
              <span>{t('admin.users.detail.verifyBtn')}</span>
            </Button>
          ) : null}
        </div>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-4">
            <UserAvatar
              avatar={detail.avatar ?? null}
              name={detail.name}
              size={96}
              userId={detail.id}
              decorative
            />
            <div className="flex flex-col gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <h1
                  ref={headingRef}
                  tabIndex={-1}
                  className="page-title page-title-md outline-none"
                >
                  {detail.name}
                </h1>
                {isSelf ? <Badge tone="neutral">{t('admin.users.detail.selfBadgeShort')}</Badge> : null}
              </div>
              <div className="text-sm text-muted">{detail.email}</div>
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={detail.role === 'admin' ? 'ink' : 'neutral'}>
                  {t('admin.users.detail.roleBadgePrefix', {
                    role:
                      detail.role === 'admin'
                        ? t('admin.users.list.compactRoleAdmin')
                        : t('admin.users.list.compactRoleUser'),
                  })}
                </Badge>
                <Badge
                  tone={
                    detail.status === 'active'
                      ? 'outline'
                      : detail.status === 'deactivated'
                        ? 'neutral'
                        : 'destructive'
                  }
                >
                  {detail.status === 'active' ? (
                    <CheckCircle2 size={13} aria-hidden="true" />
                  ) : detail.status === 'deactivated' ? (
                    <UserX size={13} aria-hidden="true" />
                  ) : (
                    <Lock size={13} aria-hidden="true" />
                  )}
                  <span>
                    {detail.status === 'active'
                      ? t('admin.users.detail.statusActiveFull')
                      : detail.status === 'deactivated'
                        ? t('admin.users.detail.statusDeactivated')
                        : t('admin.users.detail.statusSuspended')}
                  </span>
                </Badge>
                <Badge tone={verified ? 'ink' : 'neutral'}>
                  {verified ? (
                    <ShieldCheck size={13} aria-hidden="true" />
                  ) : (
                    <ShieldAlert size={13} aria-hidden="true" />
                  )}
                  <span>
                    {verified
                      ? t('admin.users.detail.verifiedBadgeFull')
                      : t('admin.users.detail.unverifiedBadgeFull')}
                  </span>
                </Badge>
                <Badge tone={ownershipProven ? 'ink' : 'outline'}>
                  {ownershipProven ? (
                    <MailCheck size={13} aria-hidden="true" />
                  ) : (
                    <MailQuestion size={13} aria-hidden="true" />
                  )}
                  <span>
                    {ownershipProven
                      ? t('admin.users.detail.ownershipProvenFull')
                      : t('admin.users.detail.ownershipUnprovenFull')}
                  </span>
                </Badge>
              </div>
              <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums mt-1">
                <span>
                  {t('admin.users.detail.createdAtLine', {
                    time: formatEventDateTime(detail.created_at, locale),
                  })}
                </span>
                <span>
                  {t('admin.users.detail.lastLoginLabel')}{' '}
                  {detail.last_login_at
                    ? formatEventDateTime(detail.last_login_at, locale)
                    : t('admin.users.detail.neverLoggedIn')}
                </span>
              </div>
              <div className="text-xs text-subtle">{t('admin.users.detail.avatarAdminNotice')}</div>
            </div>
          </div>
        </div>
      </Card>

      {detail.status === 'deactivated' ? (
        <Alert tone="info" title={t('admin.users.detail.deactivatedBannerTitle')}>
          <div>
            {detail.status_reason
              ? t('admin.users.detail.reasonPrefix', { reason: detail.status_reason })
              : t('admin.users.detail.noReasonNote')}
          </div>
          {detail.deactivated_at || detail.status_changed_at ? (
            <div className="text-xs mt-1 tabular-nums">
              {t('admin.users.detail.closedAtLabel')}{' '}
              {formatEventDateTime(detail.deactivated_at || detail.status_changed_at, locale)}
            </div>
          ) : null}
        </Alert>
      ) : detail.status === 'suspended' ? (
        <Alert tone="destructive" title={t('admin.users.detail.suspendedBannerTitle')}>
          <div>
            {detail.status_reason
              ? t('admin.users.detail.reasonPrefix', { reason: detail.status_reason })
              : t('admin.users.detail.noReasonNote')}
          </div>
          {detail.status_changed_at ? (
            <div className="text-xs mt-1 tabular-nums">
              {t('admin.users.detail.updatedAtLabel')}{' '}
              {formatEventDateTime(detail.status_changed_at, locale)}
            </div>
          ) : null}
        </Alert>
      ) : null}

      <UserVerificationSection
        detail={detail}
        verified={verified}
        verificationMethod={verificationMethod}
        verifiedAt={verifiedAt}
        ownershipProven={ownershipProven}
        canVerifyManually={canVerifyManually}
        policySettings={policySettings}
        policyError={policyError}
        onOpenVerifyModal={openVerifyModal}
      />

      <div className="grid-2">
        <UserRoleStatusCard
          detail={detail}
          isSelf={isSelf}
          isDeactivated={isDeactivated}
          canChangeStatus={canChangeStatus}
          roleBusy={roleBusy}
          statusBusy={statusBusy}
          suspendOpen={suspendOpen}
          suspendReason={suspendReason}
          suspendReasonError={suspendReasonError}
          onRoleChange={(nextRole) => void handleRoleChange(nextRole)}
          onOpenSuspend={() => {
            setSuspendReason('');
            setSuspendReasonError(null);
            setSuspendOpen(true);
          }}
          onCloseSuspend={() => setSuspendOpen(false)}
          onSuspendReasonChange={(value) => {
            setSuspendReason(value);
            if (suspendReasonError) setSuspendReasonError(null);
          }}
          onConfirmSuspend={() => void handleSuspend()}
          onReactivate={() => void handleReactivate()}
        />

        <UserParticipationSummary detail={detail} />
      </div>

      {userId ? <UserAttendanceHistoryCard userId={userId} detail={detail} /> : null}

      <VerifyAccountModal
        open={verifyOpen}
        target={detail}
        reason={verifyReason}
        reasonError={verifyReasonError}
        submitError={verifySubmitError}
        submitting={verifyBusy}
        onReasonChange={(value) => {
          setVerifyReason(value);
          if (verifyReasonError) setVerifyReasonError(null);
        }}
        onClose={closeVerifyModal}
        onConfirm={() => void handleConfirmVerify()}
      />

      <ManualEmailModal
        open={manualEmailOpen}
        onClose={() => setManualEmailOpen(false)}
        initialUser={{ id: detail.id, name: detail.name, email: detail.email }}
        onDispatched={() => void loadDetail()}
      />
    </div>
  );
}
