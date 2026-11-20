import { useCallback, useEffect, useState } from 'react';
import { useParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import type { AdminRegistrationView } from '../../../types/api';

export function useRegistrationDetailData() {
  const { registrationId } = useParams<{ registrationId: string; }>();
  const user = useSafeAuthUser();

  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);

  const [submitting, setSubmitting] = useState<'approve' | 'reject' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  // Priority Override Modal (API-50)
  const [priorityModalOpen, setPriorityModalOpen] = useState(false);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReasonError, setOverrideReasonError] = useState<string | null>(null);
  const [overrideModalError, setOverrideModalError] = useState<string | null>(null);
  const [overrideRankHint, setOverrideRankHint] = useState<{
    rank: number | null;
    ahead: number | null;
  }>({ rank: null, ahead: null });

  // Grant Extra Slot Modal (API-86)
  const [grantModalOpen, setGrantModalOpen] = useState(false);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  // Revoke Extra Slot Modal (API-88)
  const [revokeModalOpen, setRevokeModalOpen] = useState(false);
  const [revokeReason, setRevokeReason] = useState('');
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revokeSubmitting, setRevokeSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());

  const load = useCallback(async () => {
    if (!registrationId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registrationId)}`,
      );
      setRegistration(res);
      setNowMs(Date.now());
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [registrationId]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  return {
    registrationId, user, registration, setRegistration, loading, loadError, approveNote, setApproveNote,
    rejectNote, setRejectNote, approveNoteError, setApproveNoteError, rejectNoteError,
    setRejectNoteError, submitting, setSubmitting, actionError, setActionError, actionSuccess,
    setActionSuccess, priorityModalOpen, setPriorityModalOpen, overrideReason, setOverrideReason,
    overrideReasonError, setOverrideReasonError, overrideModalError, setOverrideModalError,
    overrideRankHint, setOverrideRankHint, grantModalOpen, setGrantModalOpen, grantReason,
    setGrantReason, grantError, setGrantError, grantSubmitting, setGrantSubmitting, revokeModalOpen,
    setRevokeModalOpen, revokeReason, setRevokeReason, revokeError, setRevokeError, revokeSubmitting,
    setRevokeSubmitting, nowMs, load,
  };
}
export type RegistrationDetailData = ReturnType<typeof useRegistrationDetailData>;
