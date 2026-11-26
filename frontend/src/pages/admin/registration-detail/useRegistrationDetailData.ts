import { useCallback, useEffect, useState } from 'react';
import { useParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import type { AdminRegistrationView } from '../../../types/api';

export function useRegistrationDetailData() {
  const { registrationId } = useParams<{ registrationId: string }>();
  const user = useSafeAuthUser();
  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [revokeNote, setRevokeNote] = useState('');
  const [moderationModal, setModerationModal] = useState<'reject' | 'revoke' | null>(null);
  const [revokeNoteError, setRevokeNoteError] = useState<string | null>(null);
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState<'approve' | 'reject' | 'revoke' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [confirmOverLimit, setConfirmOverLimit] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const load = useCallback(async () => {
    if (!registrationId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const response = await apiFetch<AdminRegistrationView>(`/api/v1/admin/registrations/${encodeURIComponent(registrationId)}`);
      setRegistration(response);
      setNowMs(Date.now());
    } catch (error) {
      setLoadError(getFriendlyErrorMessage(error));
    } finally {
      setLoading(false);
    }
  }, [registrationId]);

  useEffect(() => {
    Promise.resolve().then(() => void load());
  }, [load]);

  return {
    user, registrationId, registration, setRegistration, loading, loadError, approveNote, setApproveNote,
    rejectNote, setRejectNote, revokeNote, setRevokeNote, moderationModal, setModerationModal,
    revokeNoteError, setRevokeNoteError, approveNoteError, setApproveNoteError, rejectNoteError,
    setRejectNoteError, submitting, setSubmitting, actionError, setActionError, actionSuccess,
    setActionSuccess, confirmOverLimit, setConfirmOverLimit, nowMs, load,
  };
}

export type RegistrationDetailData = ReturnType<typeof useRegistrationDetailData>;
