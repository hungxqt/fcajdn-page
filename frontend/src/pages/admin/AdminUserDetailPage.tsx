import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useParams } from "react-router-dom";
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
} from "lucide-react";
import { AdminPage } from "../../components/admin/AdminPage";
import { ApplicantProfileLinks } from "../../components/admin/ApplicantProfileSummary";
import { cloudExperienceLabel } from "../../components/admin/applicantProfileLabels";
import { ManualEmailModal } from "../../components/admin/ManualEmailModal";
import {
  UserAttendanceHistoryCard,
  UserParticipationSummary,
} from "../../components/admin/UserParticipationSummary";
import { UserRoleStatusCard } from "../../components/admin/UserRoleStatusCard";
import { UserVerificationSection } from "../../components/admin/UserVerificationSection";
import { VerifyAccountModal } from "../../components/admin/VerifyAccountModal";
import { Alert } from "../../components/ui/Alert";
import { buttonVariants, Button } from "../../components/ui/Button";
import { Badge, Card } from "../../components/ui/Card";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import { UserAvatar } from "../../components/ui/UserAvatar";
import { useAuth } from "../../context/AuthContext";
import {
  getVerificationMethod,
  getVerificationTimestamp,
  isAccountVerified,
  validateVerifyReason,
} from "../../lib/accountVerification";
import {
  ApiError,
  apiFetch,
  getAdminEmailOwnershipSettings,
} from "../../lib/api";
import { extractFieldErrors, getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import { countChars } from "../../lib/validation";
import type {
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  AdminUserView,
  AdminVerifyAccountResult,
  UserRole,
} from "../../types/api";

export function AdminUserDetailPage() {
  const { userId } = useParams<{ userId: string }>();
  const { user: currentUser, refreshUser } = useAuth();

  const [detail, setDetail] = useState<AdminUserDetailView | null>(null);
  useDocumentTitle(detail ? `User: ${detail.name}` : null, {
    fallbackTitle: "User details",
  });
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [roleBusy, setRoleBusy] = useState(false);

  const [verifyOpen, setVerifyOpen] = useState(false);
  const [verifyReason, setVerifyReason] = useState("");
  const [verifyReasonError, setVerifyReasonError] = useState<string | null>(
    null,
  );
  const [verifySubmitError, setVerifySubmitError] = useState<string | null>(
    null,
  );
  const [verifyBusy, setVerifyBusy] = useState(false);

  const [suspendOpen, setSuspendOpen] = useState(false);
  const [suspendReason, setSuspendReason] = useState("");
  const [suspendReasonError, setSuspendReasonError] = useState<string | null>(
    null,
  );
  const [statusBusy, setStatusBusy] = useState(false);
  const [manualEmailOpen, setManualEmailOpen] = useState(false);

  const [policySettings, setPolicySettings] =
    useState<AdminEmailOwnershipSettingsView | null>(null);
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
        if (err instanceof DOMException && err.name === "AbortError") return;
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
        if (err instanceof DOMException && err.name === "AbortError") return;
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
          method: "PATCH",
          body: { role: nextRole },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(
        `Changed role for ${updated.name} to ${updated.role === "admin" ? "Admin" : "User"}.`,
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setRoleBusy(false);
    }
  };

  const openVerifyModal = (trigger: HTMLButtonElement | null) => {
    verifyTriggerRef.current = trigger;
    setVerifyReason("");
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
          method: "POST",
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
              verification_audit:
                result.verification_audit ?? prev.verification_audit ?? null,
            }
          : null,
      );
      setVerifyOpen(false);
      setActionSuccess(
        `Verified account for ${result.name} (${result.email}).`,
      );
      window.setTimeout(() => {
        headingRef.current?.focus();
      }, 0);
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) {
        setVerifyOpen(false);
        setActionError(getFriendlyErrorMessage(err));
        await refreshUser?.().catch(() => {});
        void loadDetail();
        window.setTimeout(() => {
          headingRef.current?.focus();
        }, 0);
        return;
      }
      const fieldErrors = extractFieldErrors(err);
      if (fieldErrors.reason) {
        setVerifyReasonError(fieldErrors.reason);
      }
      setVerifySubmitError(getFriendlyErrorMessage(err));
    } finally {
      setVerifyBusy(false);
    }
  };

  const handleSuspend = async () => {
    if (!detail) return;
    const trimmed = suspendReason.trim();
    if (!trimmed) {
      setSuspendReasonError("Enter a reason for suspending the account.");
      return;
    }
    if (suspendReason.includes("\0")) {
      setSuspendReasonError("Reason contains invalid characters.");
      return;
    }
    if (countChars(trimmed) > 1000) {
      setSuspendReasonError("Suspension reason must be no more than 1000 characters.");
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
          method: "POST",
          body: { reason: trimmed },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setSuspendOpen(false);
      setSuspendReason("");
      setActionSuccess(`Suspended account for ${updated.name}.`);
    } catch (err) {
      setSuspendReasonError(getFriendlyErrorMessage(err));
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
          method: "POST",
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(`Reactivated account for ${updated.name}.`);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setStatusBusy(false);
    }
  };

  if (loading && !detail) {
    return <LoadingState label="Loading account details..." />;
  }

  if (loadError) {
    return (
      <div className="ui-flex-col ui-gap-4">
        <Link
          to="/admin/users"
          className={buttonVariants({
            variant: "outline",
            size: "sm",
            className: "w-fit",
          })}
        >
          <ArrowLeft size={14} aria-hidden="true" />
          <span>Back to users</span>
        </Link>
        <Alert
          tone="destructive"
          title="Could not load account details"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadDetail()}
            >
              Try again
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!detail) {
    return <EmptyState title="User not found" />;
  }

  const isSelf = currentUser?.id === detail.id;
  const isDeactivated = detail.status === "deactivated";
  const isViewerActiveAdmin =
    currentUser?.role === "admin" &&
    currentUser.status !== "suspended" &&
    currentUser.status !== "deactivated";
  const verified = isAccountVerified(detail);
  const verificationMethod = getVerificationMethod(detail);
  const verifiedAt = getVerificationTimestamp(detail);
  const ownershipProven = detail.email_ownership?.status === "proven";
  const canVerifyManually =
    !verified && isViewerActiveAdmin && !isSelf && !isDeactivated;
  const canChangeStatus = !isSelf && !isDeactivated && detail.role !== "admin";
  const profile = detail.profile;
  const profileRows = profile ? [
    ["Occupation", profile.occupation_status === "student" ? "Student" :
      profile.occupation_status === "working" ? "Working professional" : null],
    ["School", profile.school_name],
    ["Company", profile.company_name],
    ["Job title", profile.job_title],
    ["Cloud experience", profile.cloud_experience_band && cloudExperienceLabel(profile.cloud_experience_band)],
  ].filter(([, value]) => Boolean(value)) : [];

  return (
    <AdminPage>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <Link
          to="/admin/users"
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          <ArrowLeft size={14} aria-hidden="true" />
          <span>Back to users</span>
        </Link>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Link
            to={`/admin/audit-logs?target_type=user&target_id=${encodeURIComponent(detail.id)}`}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            <ScrollText size={14} aria-hidden="true" />
            <span>View audit log</span>
          </Link>
          <Button
            variant="outline"
            size="sm"
            onClick={() => setManualEmailOpen(true)}
          >
            <MailPlus size={14} aria-hidden="true" />
            <span>Send email manually</span>
          </Button>
          {canVerifyManually ? (
            <Button
              variant="primary"
              size="sm"
              onClick={(e) => openVerifyModal(e.currentTarget)}
            >
              <ShieldCheck size={15} aria-hidden="true" />
              <span>Verify account</span>
            </Button>
          ) : null}
        </div>
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="min-w-0">
          <div className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-start">
            <UserAvatar
              avatar={detail.avatar ?? null}
              name={detail.name}
              size={96}
              userId={detail.id}
              decorative
            />
            <div className="ui-flex-col ui-gap-2 min-w-0">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <h1
                  ref={headingRef}
                  tabIndex={-1}
                  className="ui-m-0 break-words text-2xl font-semibold leading-heading tracking-heading text-text-strong outline-none sm:text-5xl"
                >
                  {detail.name}
                </h1>
                {isSelf ? <Badge tone="neutral">You</Badge> : null}
              </div>
              <div className="break-all text-sm text-text-muted">
                {detail.email}
              </div>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <Badge tone={detail.role === "admin" ? "ink" : "neutral"}>
                  Role: {detail.role === "admin" ? "Admin" : "User"}
                </Badge>
                <Badge
                  tone={
                    detail.status === "active"
                      ? "outline"
                      : detail.status === "deactivated"
                        ? "neutral"
                        : "destructive"
                  }
                >
                  {detail.status === "active" ? (
                    <CheckCircle2 size={13} aria-hidden="true" />
                  ) : detail.status === "deactivated" ? (
                    <UserX size={13} aria-hidden="true" />
                  ) : (
                    <Lock size={13} aria-hidden="true" />
                  )}
                  <span>
                    {detail.status === "active"
                      ? "Active"
                      : detail.status === "deactivated"
                        ? "Deactivated"
                        : "Suspended"}
                  </span>
                </Badge>
                <Badge tone={verified ? "ink" : "neutral"}>
                  {verified ? (
                    <ShieldCheck size={13} aria-hidden="true" />
                  ) : (
                    <ShieldAlert size={13} aria-hidden="true" />
                  )}
                  <span>
                    {verified
                      ? "Account verified"
                      : "Account not verified"}
                  </span>
                </Badge>
                <Badge tone={ownershipProven ? "ink" : "outline"}>
                  {ownershipProven ? (
                    <MailCheck size={13} aria-hidden="true" />
                  ) : (
                    <MailQuestion size={13} aria-hidden="true" />
                  )}
                  <span>
                    {ownershipProven
                      ? "Email ownership verified"
                      : "Email ownership not verified"}
                  </span>
                </Badge>
              </div>
              <div className="ui-flex ui-flex-wrap ui-gap-4 text-xs text-text-muted tabular-nums">
                <span>Created: {formatEventDateTime(detail.created_at)}</span>
                <span>
                  Last sign-in:{" "}
                  {detail.last_login_at
                    ? formatEventDateTime(detail.last_login_at)
                    : "Never signed in"}
                </span>
              </div>
              <div className="text-xs text-text-subtle">
                Profile photos are shown for reference only. Admins cannot edit or
                delete another user's profile photo.
              </div>
            </div>
          </div>
        </div>
      </Card>

      {detail.status === "deactivated" ? (
        <Alert
          tone="info"
          title="Account was permanently deactivated by its owner"
        >
          <div>
            {detail.status_reason
              ? `Reason: ${detail.status_reason}`
              : "No reason note."}
          </div>
          {detail.deactivated_at || detail.status_changed_at ? (
            <div className="pt-1 text-xs tabular-nums">
              Deactivated at:{" "}
              {formatEventDateTime(
                detail.deactivated_at || detail.status_changed_at,
              )}
            </div>
          ) : null}
        </Alert>
      ) : detail.status === "suspended" ? (
        <Alert tone="destructive" title="Account is suspended">
          <div>
            {detail.status_reason
              ? `Reason: ${detail.status_reason}`
              : "No reason note."}
          </div>
          {detail.status_changed_at ? (
            <div className="pt-1 text-xs tabular-nums">
              Updated at: {formatEventDateTime(detail.status_changed_at)}
            </div>
          ) : null}
        </Alert>
      ) : null}

      <Card role="region" aria-labelledby="applicant-profile-heading">
        <h2 id="applicant-profile-heading" className="ui-m-0 text-lg font-semibold text-text-strong">
          Applicant profile
        </h2>
        {profile && (profileRows.length > 0 || profile.linkedin_url || profile.facebook_url) ? (
          <div className="ui-flex-col ui-gap-3 pt-3">
            {profileRows.length > 0 ? (
              <dl className="ui-m-0 grid grid-cols-1 ui-gap-3 text-sm sm:grid-cols-2">
                {profileRows.map(([label, value]) => (
                  <div key={label} className="min-w-0">
                    <dt className="text-text-muted">{label}</dt>
                    <dd className="ui-m-0 break-words text-text-strong">{value}</dd>
                  </div>
                ))}
              </dl>
            ) : null}
            <ApplicantProfileLinks applicant={profile} />
          </div>
        ) : (
          <p className="ui-m-0 pt-3 text-sm text-text-muted">No applicant profile yet</p>
        )}
      </Card>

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

      <div className="grid grid-cols-1 ui-gap-6 xl:grid-cols-2">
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
            setSuspendReason("");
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

      {userId ? (
        <UserAttendanceHistoryCard userId={userId} detail={detail} />
      ) : null}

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
    </AdminPage>
  );
}
