import { useCallback, useEffect, useRef, useState, type ChangeEvent, type FormEvent } from 'react';
import { AudioLines, Trash2, UserPlus, Users } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { LoadingState } from '../ui/Feedback';
import { TextInput } from '../ui/FormFields';
import {
  inviteSubmissionCoSpeaker,
  listSubmissionCoSpeakers,
  revokeSubmissionCoSpeaker,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { analyzeUploadedRehearsalAudio, type RehearsalAnalysisResult } from '../../lib/wasmAudio';
import type { CoSpeakerInviteView } from '../../types/api';

const CO_SPEAKER_BADGE_TONE: Record<CoSpeakerInviteView['status'], 'ink' | 'neutral' | 'outline' | 'destructive'> = {
  accepted: 'ink',
  pending: 'outline',
  declined: 'neutral',
  revoked: 'destructive',
};

export function SubmissionCoSpeakersPanel({
  submissionId,
  canManageCoSpeakers,
  showAudioRehearsal = false,
}: {
  submissionId: string;
  canManageCoSpeakers: boolean;
  showAudioRehearsal?: boolean;
}) {
  const [invites, setInvites] = useState<CoSpeakerInviteView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [email, setEmail] = useState('');
  const [inviting, setInviting] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [confirmRevoke, setConfirmRevoke] = useState<CoSpeakerInviteView | null>(null);
  const [revoking, setRevoking] = useState(false);

  const [audioBusy, setAudioBusy] = useState(false);
  const [audioError, setAudioError] = useState<string | null>(null);
  const [audioResult, setAudioResult] = useState<RehearsalAnalysisResult | null>(null);
  const hasLoadedRef = useRef(false);

  const loadInvites = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const res = await listSubmissionCoSpeakers(submissionId, signal);
      if (!signal?.aborted) {
        setInvites(Array.isArray(res?.data) ? res.data : []);
        setError(null);
        hasLoadedRef.current = true;
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) setLoading(false);
    }
  }, [submissionId]);

  useEventStream({
    module: 'realtime.speaker_proposals',
    topics: ['me:submissions'],
    enabled: Boolean(submissionId),
    onEvent: () => void loadInvites(undefined, true),
    onResync: () => void loadInvites(undefined, true),
  });

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadInvites(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadInvites]);

  const handleInvite = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = email.trim();
    if (!trimmed || inviting) return;
    setInviting(true);
    setError(null);
    setMsg(null);
    try {
      const created = await inviteSubmissionCoSpeaker(submissionId, { email: trimmed });
      setInvites((prev) => [created, ...prev]);
      setEmail('');
      setMsg(`Co-speaker invitation sent to ${created.email}.`);
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setInviting(false);
    }
  };

  const handleRevoke = async () => {
    if (!confirmRevoke || revoking) return;
    setRevoking(true);
    setError(null);
    try {
      await revokeSubmissionCoSpeaker(submissionId, confirmRevoke.id);
      setInvites((prev) => prev.filter((item) => item.id !== confirmRevoke.id));
      setConfirmRevoke(null);
      setMsg('Co-speaker invitation revoked.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setRevoking(false);
    }
  };

  const handleAudioFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    setAudioBusy(true);
    setAudioError(null);
    try {
      const analysis = await analyzeUploadedRehearsalAudio(file);
      setAudioResult(analysis);
    } catch (err) {
      setAudioError(err instanceof Error ? err.message : 'Unable to decode this audio file.');
      setAudioResult(null);
    } finally {
      setAudioBusy(false);
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <Card>
        <h2 className="section-title mb-1 flex items-center gap-2">
          <Users className="size-ext-16" aria-hidden="true" />
          Co-speakers
        </h2>
        <p className="text-sm text-text-muted ui-m-0">
          Invite co-speakers who already have a verified account on FCAJ Da Nang. Accepted co-speakers receive their own speaker pass once this talk is approved.
        </p>

        {msg ? <Alert tone="success" className="mt-3">{msg}</Alert> : null}
        {error ? <Alert tone="destructive" className="mt-3">{error}</Alert> : null}

        {canManageCoSpeakers ? (
          <form className="mt-4 ui-flex ui-flex-wrap ui-items-end ui-gap-3" onSubmit={handleInvite} noValidate>
            <div className="flex-1 min-w-48">
              <TextInput
                id="co-speaker-email"
                type="email"
                label="Co-speaker email"
                placeholder="colleague@example.com"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
              />
            </div>
            <Button type="submit" loading={inviting} disabled={!email.trim()}>
              <UserPlus className="size-ext-16" aria-hidden="true" />
              Invite co-speaker
            </Button>
          </form>
        ) : null}

        <div className="mt-4 ui-flex ui-flex-col ui-gap-2">
          {loading ? (
            <LoadingState label="Loading co-speakers..." />
          ) : invites.length === 0 ? (
            <p className="ui-m-0 text-sm text-text-subtle">No co-speakers invited yet.</p>
          ) : (
            invites.map((invite) => (
              <Card compact key={invite.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                <div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <strong className="text-text-strong">{invite.name}</strong>
                    <Badge tone={CO_SPEAKER_BADGE_TONE[invite.status]}>{invite.status}</Badge>
                  </div>
                  <div className="text-xs text-text-subtle mt-1">
                    {invite.email} · Invited {formatEventDateTime(invite.created_at)}
                  </div>
                </div>
                {canManageCoSpeakers && (invite.status === 'pending' || invite.status === 'accepted') ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="destructive-outline"
                    onClick={() => setConfirmRevoke(invite)}
                  >
                    <Trash2 className="size-ext-16" aria-hidden="true" />
                    Revoke
                  </Button>
                ) : null}
              </Card>
            ))
          )}
        </div>
      </Card>

      {showAudioRehearsal ? (
        <Card>
          <h2 className="section-title mb-1 flex items-center gap-2">
            <AudioLines className="size-ext-16" aria-hidden="true" />
            Speaker audio rehearsal level check
          </h2>
          <p className="text-sm text-text-muted ui-m-0">
            Select a short pre-recorded rehearsal audio sample (WAV, MP3, M4A, or OGG) to verify voice loudness and headroom locally in your browser. No audio is uploaded or recorded from a microphone.
          </p>
          <div className="mt-4">
            <label className="ui-flex ui-flex-col ui-gap-1 text-sm font-medium text-text-default">
              <span>Choose audio recording</span>
              <input
                type="file"
                accept="audio/*"
                disabled={audioBusy}
                onChange={(e) => void handleAudioFileChange(e)}
                className="text-sm text-text-default"
              />
            </label>
          </div>
          {audioBusy ? <p className="text-sm text-text-muted mt-3 ui-m-0">Analyzing audio sample...</p> : null}
          {audioError ? <Alert tone="destructive" className="mt-3">{audioError}</Alert> : null}
          {audioResult ? (
            <ui-card variant="highlight" className="mt-4">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <Badge tone={audioResult.verdict === 'optimal' ? 'ink' : 'destructive'}>
                  Level: {audioResult.verdict}
                </Badge>
                <span className="text-xs font-mono text-text-muted tabular-nums">
                  RMS {audioResult.rmsDb} dBFS · Peak {audioResult.peakDb} dBFS · Clipped {audioResult.clippedSamples}
                </span>
              </div>
              <p className="ui-m-0 mt-2 text-sm text-text-default">{audioResult.recommendation}</p>
            </ui-card>
          ) : null}
        </Card>
      ) : null}

      <ConfirmDialog
        open={Boolean(confirmRevoke)}
        title="Revoke co-speaker invitation"
        description={`Remove ${confirmRevoke?.name ?? 'this co-speaker'} from your submission? Their co-speaker ticket (if already approved) will be invalidated immediately.`}
        confirmLabel="Revoke co-speaker"
        destructive
        busy={revoking}
        onConfirm={() => void handleRevoke()}
        onCancel={() => setConfirmRevoke(null)}
      />
    </div>
  );
}
