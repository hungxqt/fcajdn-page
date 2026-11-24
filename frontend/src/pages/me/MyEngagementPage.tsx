import { useCallback, useEffect, useState, type ChangeEvent } from 'react';
import { Award, Calendar, Check, Copy, Mic, RefreshCw, Sparkles, X } from 'lucide-react';
import { Link } from 'react-router-dom';
import { AccountFrame } from '../../components/me/AccountFrame';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { LoadingState } from '../../components/ui/Feedback';
import {
  acceptCoSpeakerInvitation,
  declineCoSpeakerInvitation,
  getMyBadges,
  getMyCalendarFeed,
  listMyCoSpeakerInvitations,
  rotateMyCalendarFeed,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { analyzeUploadedRehearsalAudio, type RehearsalAnalysisResult } from '../../lib/wasmAudio';
import type { MyCalendarFeedView, MyCoSpeakerInvitationView, UserBadgeView } from '../../types/api';

export function MyEngagementPage() {
  useDocumentTitle('Badges, invites & calendar feed');

  const [invitations, setInvitations] = useState<MyCoSpeakerInvitationView[]>([]);
  const [badges, setBadges] = useState<UserBadgeView[]>([]);
  const [earnedCount, setEarnedCount] = useState(0);
  const [totalBadges, setTotalBadges] = useState(0);
  const [feed, setFeed] = useState<MyCalendarFeedView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);
  const [busyInviteId, setBusyInviteId] = useState<string | null>(null);
  const [rotateConfirmOpen, setRotateConfirmOpen] = useState(false);
  const [rotatingFeed, setRotatingFeed] = useState(false);
  const [copiedFeed, setCopiedFeed] = useState(false);

  const [audioBusy, setAudioBusy] = useState(false);
  const [audioError, setAudioError] = useState<string | null>(null);
  const [audioResult, setAudioResult] = useState<RehearsalAnalysisResult | null>(null);

  const loadAll = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const [invRes, badgeRes, feedRes] = await Promise.all([
        listMyCoSpeakerInvitations(signal),
        getMyBadges(signal),
        getMyCalendarFeed(signal),
      ]);
      setInvitations(Array.isArray(invRes?.data) ? invRes.data : []);
      setBadges(Array.isArray(badgeRes?.data) ? badgeRes.data : []);
      setEarnedCount(badgeRes?.earned_count ?? 0);
      setTotalBadges(badgeRes?.total_count ?? 0);
      setFeed(feedRes && typeof feedRes === 'object' && 'feed_url' in feedRes ? feedRes : null);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAll(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAll]);

  const handleRespondInvite = async (id: string, accept: boolean) => {
    if (busyInviteId) return;
    setBusyInviteId(id);
    setError(null);
    setActionMsg(null);
    try {
      const updated = accept
        ? await acceptCoSpeakerInvitation(id, {})
        : await declineCoSpeakerInvitation(id);
      setInvitations((prev) => prev.map((row) => (row.id === updated.id ? updated : row)));
      setActionMsg(accept ? 'Co-speaker invitation accepted.' : 'Co-speaker invitation declined.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setBusyInviteId(null);
    }
  };

  const handleRotateFeed = async () => {
    if (rotatingFeed) return;
    setRotatingFeed(true);
    setError(null);
    try {
      const next = await rotateMyCalendarFeed();
      setFeed(next);
      setRotateConfirmOpen(false);
      setActionMsg('Personal calendar feed URL rotated. Copy the new URL into your calendar app.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setRotatingFeed(false);
    }
  };

  const handleCopyUrl = async (raw: string) => {
    try {
      await navigator.clipboard.writeText(raw);
      setCopiedFeed(true);
      window.setTimeout(() => setCopiedFeed(false), 2000);
    } catch {
      setError('Copy failed. Select and copy the URL manually.');
    }
  };

  const handleAudioCheck = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    setAudioBusy(true);
    setAudioError(null);
    try {
      const result = await analyzeUploadedRehearsalAudio(file);
      setAudioResult(result);
    } catch (err) {
      setAudioError(err instanceof Error ? err.message : 'Unable to decode selected audio file.');
      setAudioResult(null);
    } finally {
      setAudioBusy(false);
    }
  };

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
        <header className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <div>
            <h1 className="m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
              My community hub
            </h1>
            <p className="ui-m-0 mt-1 text-sm text-text-muted">
              Manage co-speaker invitations, your personal .ics calendar subscription, achievement badges, and rehearsal checks.
            </p>
          </div>
          <Button asChild variant="outline">
            <Link to="/me">← Back to My events</Link>
          </Button>
        </header>

        {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
        {error ? <Alert tone="destructive">{error}</Alert> : null}

        {loading ? (
          <LoadingState label="Loading your community hub..." />
        ) : (
          <>
            {/* Co-speaker invitations */}
            <Card>
              <h2 className="section-title mb-2 flex items-center gap-2">
                <Mic className="size-5" aria-hidden="true" />
                Co-speaker invitations
              </h2>
              {invitations.length === 0 ? (
                <p className="ui-m-0 text-sm text-text-muted">No co-speaker invitations right now.</p>
              ) : (
                <div className="ui-flex ui-flex-col ui-gap-3">
                  {invitations.map((inv) => (
                    <Card compact key={inv.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                      <div className="min-w-0">
                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                          <Link to={`/events/${inv.event_id}`} className="font-semibold text-text-strong underline">
                            {inv.topic_title}
                          </Link>
                          <Badge tone={inv.status === 'accepted' ? 'ink' : 'outline'}>
                            {inv.status}
                          </Badge>
                        </div>
                        <div className="text-xs text-text-subtle mt-1">
                          {inv.event_title} · Invited by {inv.invited_by_name}
                        </div>
                      </div>
                      {inv.status === 'pending' ? (
                        <div className="ui-flex ui-items-center ui-gap-2">
                          <Button
                            size="sm"
                            loading={busyInviteId === inv.id}
                            onClick={() => void handleRespondInvite(inv.id, true)}
                          >
                            <Check className="size-ext-16" aria-hidden="true" />
                            Accept
                          </Button>
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={busyInviteId === inv.id}
                            onClick={() => void handleRespondInvite(inv.id, false)}
                          >
                            <X className="size-ext-16" aria-hidden="true" />
                            Decline
                          </Button>
                        </div>
                      ) : inv.participation_id ? (
                        <Button asChild size="sm" variant="outline">
                          <Link to={`/me/events/${inv.event_id}`}>View event pass</Link>
                        </Button>
                      ) : null}
                    </Card>
                  ))}
                </div>
              )}
            </Card>

            {/* Personal subscribable .ics calendar feed (F36) */}
            <Card>
              <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                <div>
                  <h2 className="section-title mb-1 flex items-center gap-2">
                    <Calendar className="size-5" aria-hidden="true" />
                    Personal .ics calendar subscription
                  </h2>
                  <p className="text-sm text-text-muted ui-m-0">
                    Subscribe in Apple Calendar, Google Calendar, or Outlook to keep your confirmed events synced automatically.
                  </p>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  loading={rotatingFeed}
                  onClick={() => (feed?.has_token ? setRotateConfirmOpen(true) : void handleRotateFeed())}
                >
                  <RefreshCw className="size-ext-16" aria-hidden="true" />
                  {feed?.has_token ? 'Rotate private URL' : 'Generate private URL'}
                </Button>
              </div>
              {feed?.feed_url ? (
                <div className="mt-4 ui-flex ui-flex-wrap ui-items-center ui-gap-2 rounded-md border border-border-hairline bg-surface-muted p-3">
                  <code className="min-w-0 flex-1 break-all text-xs font-mono">{feed.feed_url}</code>
                  <Button type="button" size="sm" variant="secondary" onClick={() => void handleCopyUrl(feed.feed_url!)}>
                    <Copy className="size-ext-16" aria-hidden="true" />
                    {copiedFeed ? 'Copied' : 'Copy URL'}
                  </Button>
                </div>
              ) : feed?.has_token ? (
                <p className="ui-m-0 mt-3 text-sm text-text-subtle">
                  A private feed URL is active (last rotated {feed.rotated_at ? formatEventDateTime(feed.rotated_at) : 'earlier'}). For security, secret URLs are only displayed immediately after rotation.
                </p>
              ) : (
                <p className="ui-m-0 mt-3 text-sm text-text-subtle">
                  Public feed: <code className="font-mono text-xs">{feed?.public_feed_url}</code>
                </p>
              )}
            </Card>

            {/* Gamified Achievement Badges */}
            <Card>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 mb-4">
                <h2 className="section-title m-0 flex items-center gap-2">
                  <Award className="size-5" aria-hidden="true" />
                  Achievement badges
                </h2>
                <Badge tone="ink">
                  {earnedCount} / {totalBadges} earned
                </Badge>
              </div>
              <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2 lg:grid-cols-3">
                {badges.map((badge) => (
                  <ui-card key={badge.id} variant={badge.earned ? 'highlight' : 'muted'}>
                    <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                      <strong className="text-text-strong">{badge.name}</strong>
                      <Badge tone={badge.earned ? 'ink' : 'outline'}>
                        {badge.earned ? 'Earned' : 'Locked'}
                      </Badge>
                    </div>
                    <p className="ui-m-0 mt-2 text-xs text-text-muted">{badge.description}</p>
                    {badge.awarded_at ? (
                      <p className="ui-m-0 mt-2 text-xs text-text-subtle tabular-nums">
                        Earned {formatEventDateTime(badge.awarded_at)}
                      </p>
                    ) : null}
                  </ui-card>
                ))}
              </div>
            </Card>

            {/* Offline Speaker Rehearsal Monitor */}
            <Card>
              <h2 className="section-title mb-1 flex items-center gap-2">
                <Sparkles className="size-5" aria-hidden="true" />
                Speaker audio rehearsal monitor
              </h2>
              <p className="text-sm text-text-muted ui-m-0">
                Check a pre-recorded talk sample locally (WAV, MP3, M4A, OGG) using AudioWorklet loudness metering without microphone capture.
              </p>
              <div className="mt-3">
                <input type="file" accept="audio/*" disabled={audioBusy} onChange={(e) => void handleAudioCheck(e)} />
              </div>
              {audioError ? <Alert tone="destructive" className="mt-3">{audioError}</Alert> : null}
              {audioResult ? (
                <p className="ui-m-0 mt-3 text-sm text-text-default">
                  <strong>{audioResult.verdict.toUpperCase()}</strong> ({audioResult.rmsDb} dBFS RMS, peak {audioResult.peakDb} dBFS): {audioResult.recommendation}
                </p>
              ) : null}
            </Card>
          </>
        )}

        <ConfirmDialog
          open={rotateConfirmOpen}
          title="Rotate personal calendar URL"
          description="Generating a new private feed URL immediately invalidates the previous secret token across all subscribed calendar apps."
          confirmLabel="Rotate URL"
          destructive
          busy={rotatingFeed}
          onConfirm={() => void handleRotateFeed()}
          onCancel={() => setRotateConfirmOpen(false)}
        />
      </div>
    </AccountFrame>
  );
}
