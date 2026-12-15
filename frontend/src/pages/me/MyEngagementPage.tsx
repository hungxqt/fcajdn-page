import { useCallback, useEffect, useMemo, useRef, useState, type ChangeEvent } from 'react';
import {
  Award,
  Ban,
  Calendar,
  CalendarPlus,
  ExternalLink,
  Check,
  Copy,
  Mic,
  RefreshCw,
  Share2,
  Sparkles,
  Trophy,
  X,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import { CalendarSubscribeDialog } from '../../components/calendar/CalendarSubscribeDialog';
import { AccountFrame } from '../../components/me/AccountFrame';
import {
  MyCertificatesPanel,
  type CertificateRoleFilter,
} from '../../components/me/MyCertificatesPanel';
import { MyRecapsPanel } from '../../components/me/MyRecapsPanel';
import { ShareCardDialog } from '../../components/share/ShareCardDialog';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { LoadingState } from '../../components/ui/Feedback';
import { SelectField } from '../../components/ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import { useEventStream } from '../../hooks/useEventStream';
import {
  acceptCoSpeakerInvitation,
  declineCoSpeakerInvitation,
  getMyBadges,
  getMyCalendarFeed,
  listMyCertificates,
  listMyCoSpeakerInvitations,
  listMyRecaps,
  revokeMyCalendarFeed,
  rotateMyCalendarFeed,
  updateMyCalendarFeedPreferences,
} from '../../lib/api';
import {
  CALENDAR_REMINDER_OPTIONS,
  parseReminderMinutes,
  type CalendarReminderMinutes,
} from '../../lib/calendarSubscribe';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { getMyMemberProfile } from '../../lib/membersApi';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import type { ShareCardPayload } from '../../lib/shareCards';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { analyzeUploadedRehearsalAudio, type RehearsalAnalysisResult } from '../../lib/wasmAudio';
import type {
  CertificateOwnerView,
  MemberProfileSettingsView,
  MyCalendarFeedView,
  MyCoSpeakerInvitationView,
  MyEventRecapSummaryView,
  PageMeta,
  UserBadgeView,
} from '../../types/api';

interface DerivedMilestone {
  slug: string;
  label: string;
  metricValue: string;
  subtitle: string;
  achieved: boolean;
  achievedAt: string | null;
}

export function MyEngagementPage() {
  useDocumentTitle('Badges, invites & calendar feed');
  const { user } = useAuth();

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
  const [revokeConfirmOpen, setRevokeConfirmOpen] = useState(false);
  const [revokingFeed, setRevokingFeed] = useState(false);
  const [savingPrefs, setSavingPrefs] = useState(false);
  const [subscribeDialogOpen, setSubscribeDialogOpen] = useState(false);
  const [copyStatus, setCopyStatus] = useState('');
  const copyTimerRef = useRef<number | null>(null);
  const copyRepeatRef = useRef(0);

  const [certificates, setCertificates] = useState<CertificateOwnerView[]>([]);
  const [certMeta, setCertMeta] = useState<PageMeta | null>(null);
  const [certPage, setCertPage] = useState(1);
  const [certRoleFilter, setCertRoleFilter] = useState<CertificateRoleFilter>('all');
  const [certsLoading, setCertsLoading] = useState(true);
  const [certsError, setCertsError] = useState<string | null>(null);

  const [recaps, setRecaps] = useState<MyEventRecapSummaryView[]>([]);
  const [recapMeta, setRecapMeta] = useState<PageMeta | null>(null);
  const [recapPage, setRecapPage] = useState(1);
  const [recapsLoading, setRecapsLoading] = useState(true);
  const [recapsError, setRecapsError] = useState<string | null>(null);

  const [sharePayload, setSharePayload] = useState<ShareCardPayload | null>(null);
  const [memberProfile, setMemberProfile] = useState<MemberProfileSettingsView | null>(null);

  const [audioBusy, setAudioBusy] = useState(false);
  const [audioError, setAudioError] = useState<string | null>(null);
  const [audioResult, setAudioResult] = useState<RehearsalAnalysisResult | null>(null);
  const loadedMainRef = useRef(false);
  const loadedCertsRef = useRef(false);
  const loadedRecapsRef = useRef(false);

  const loadAll = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && loadedMainRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const [invRes, badgeRes, feedRes] = await Promise.all([
        listMyCoSpeakerInvitations(signal),
        getMyBadges(signal),
        getMyCalendarFeed(signal),
      ]);
      if (signal?.aborted) return;
      setInvitations(Array.isArray(invRes?.data) ? invRes.data : []);
      setBadges(Array.isArray(badgeRes?.data) ? badgeRes.data : []);
      setEarnedCount(badgeRes?.earned_count ?? 0);
      setTotalBadges(badgeRes?.total_count ?? 0);
      setFeed(feedRes && typeof feedRes === 'object' && 'feed_url' in feedRes ? feedRes : null);
      loadedMainRef.current = true;
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) setLoading(false);
    }
  }, []);

  const loadCertificates = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && loadedCertsRef.current;
      if (!skipSpinner) {
        setCertsLoading(true);
        setCertsError(null);
      }
      try {
        const res = await listMyCertificates(
          {
            page: certPage,
            page_size: 10,
            role_kind: certRoleFilter === 'all' ? undefined : certRoleFilter,
          },
          signal,
        );
        if (signal?.aborted) return;
        setCertificates(Array.isArray(res?.data) ? res.data : []);
        setCertMeta(res?.meta ?? null);
        loadedCertsRef.current = true;
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
          setCertsError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) setCertsLoading(false);
      }
    },
    [certPage, certRoleFilter],
  );

  const loadRecaps = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && loadedRecapsRef.current;
      if (!skipSpinner) {
        setRecapsLoading(true);
        setRecapsError(null);
      }
      try {
        const res = await listMyRecaps({ page: recapPage, page_size: 10 }, signal);
        if (signal?.aborted) return;
        setRecaps(Array.isArray(res?.data) ? res.data : []);
        setRecapMeta(res?.meta ?? null);
        loadedRecapsRef.current = true;
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
          setRecapsError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) setRecapsLoading(false);
      }
    },
    [recapPage],
  );

  const loadMemberProfile = useCallback(async (signal?: AbortSignal) => {
    try {
      const res = await getMyMemberProfile({ signal });
      if (!signal?.aborted && typeof res?.public_profile_enabled === 'boolean') {
        setMemberProfile(res);
      }
    } catch {
      // Optional community profile summary card degrades cleanly if unavailable.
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

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadCertificates(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadCertificates]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadRecaps(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadRecaps]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadMemberProfile(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadMemberProfile]);

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:registrations', 'me:tickets'],
    onEvent: () => {
      void loadAll(undefined, true);
      void loadCertificates(undefined, true);
      void loadRecaps(undefined, true);
    },
    onResync: () => {
      void loadAll(undefined, true);
      void loadCertificates(undefined, true);
      void loadRecaps(undefined, true);
    },
  });

  useEventStream({
    module: 'realtime.speaker_proposals',
    topics: ['me:submissions'],
    onEvent: () => {
      void loadAll(undefined, true);
      void loadCertificates(undefined, true);
    },
    onResync: () => {
      void loadAll(undefined, true);
      void loadCertificates(undefined, true);
    },
  });

  useEventStream({
    module: 'realtime.community',
    topics: ['me:profile'],
    onEvent: () => {
      void loadMemberProfile();
    },
    onResync: () => {
      void loadMemberProfile();
    },
  });

  const milestones = useMemo<DerivedMilestone[]>(() => {
    const badgeMap = new Map(badges.map((b) => [b.slug, b]));
    const firstCheckIn = badgeMap.get('first-check-in');
    const regularAttendee = badgeMap.get('regular-attendee');
    const firstTalk = badgeMap.get('first-talk');
    const coSpeakerCollab = badgeMap.get('co-speaker-collab');

    const loadedAttendeeCerts = certificates.filter((c) => c.role_kind === 'attendee');
    const loadedSpeakerCerts = certificates.filter((c) => c.role_kind === 'speaker');
    const attendeeCount = Math.max(
      loadedAttendeeCerts.length,
      regularAttendee?.earned ? 3 : firstCheckIn?.earned ? 1 : 0,
    );
    const speakerCount = Math.max(
      loadedSpeakerCerts.length,
      firstTalk?.earned || coSpeakerCollab?.earned ? 1 : 0,
    );
    const recapsCount = recapMeta?.total_items ?? recaps.length;

    return [
      {
        slug: '1st-meetup',
        label: '1st Meetup Attended',
        metricValue:
          attendeeCount > 0
            ? `${attendeeCount} meetup${attendeeCount === 1 ? '' : 's'}`
            : '1 meetup',
        subtitle: 'Checked in at an FCAJ Da Nang community meetup.',
        achieved: attendeeCount >= 1 || recapsCount >= 1 || Boolean(firstCheckIn?.earned),
        achievedAt: firstCheckIn?.awarded_at ?? loadedAttendeeCerts[0]?.issued_at ?? null,
      },
      {
        slug: '3-meetups',
        label: 'Regular Attendee (3+ Meetups)',
        metricValue: `${Math.max(attendeeCount, 3)} meetups`,
        subtitle: 'Consistent member across three or more FCAJ Da Nang events.',
        achieved: attendeeCount >= 3 || Boolean(regularAttendee?.earned),
        achievedAt: regularAttendee?.awarded_at ?? null,
      },
      {
        slug: '5-meetups',
        label: '5th Meetup Milestone',
        metricValue: `${Math.max(attendeeCount, 5)} meetups`,
        subtitle: 'Attended five FCAJ Da Nang meetups and labs.',
        achieved: attendeeCount >= 5,
        achievedAt: loadedAttendeeCerts[0]?.issued_at ?? null,
      },
      {
        slug: 'first-talk',
        label: 'Community Speaker',
        metricValue: `${Math.max(speakerCount, 1)} talk${speakerCount === 1 ? '' : 's'}`,
        subtitle: 'Shared cloud or AI engineering knowledge with the community.',
        achieved:
          speakerCount >= 1 || Boolean(firstTalk?.earned) || Boolean(coSpeakerCollab?.earned),
        achievedAt:
          firstTalk?.awarded_at ??
          coSpeakerCollab?.awarded_at ??
          loadedSpeakerCerts[0]?.issued_at ??
          null,
      },
    ];
  }, [badges, certificates, recaps.length, recapMeta]);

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

  const handleRevokeFeed = async () => {
    if (revokingFeed) return;
    setRevokingFeed(true);
    setError(null);
    try {
      const next = await revokeMyCalendarFeed();
      setFeed(next);
      setRevokeConfirmOpen(false);
      setSubscribeDialogOpen(false);
      setActionMsg('Personal calendar feed URL revoked. Generate a new URL anytime to re-subscribe.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setRevokingFeed(false);
    }
  };

  const handleUpdateFeedPrefs = async (patch: {
    include_volunteer_shifts?: boolean;
    reminder_minutes?: CalendarReminderMinutes;
  }) => {
    if (savingPrefs) return;
    setSavingPrefs(true);
    setError(null);
    try {
      const next = await updateMyCalendarFeedPreferences(patch);
      setFeed(next);
      setActionMsg('Calendar feed preferences updated.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSavingPrefs(false);
    }
  };

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const handleCopyUrl = async (raw: string) => {
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    try {
      await navigator.clipboard.writeText(raw);
      copyRepeatRef.current += 1;
      const suffix = copyRepeatRef.current % 2 === 1 ? '\u00A0' : '';
      setCopyStatus(`Copied feed URL.${suffix}`);
      copyTimerRef.current = window.setTimeout(() => {
        setCopyStatus('');
        copyTimerRef.current = null;
      }, 2500);
    } catch {
      setCopyStatus('Copy failed. Select and copy the URL manually.');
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

  const handleShareCertificate = (cert: CertificateOwnerView) => {
    const verifyUrl = `/certificates/${encodeURIComponent(cert.certificate_code)}`;
    if (cert.role_kind === 'speaker') {
      setSharePayload({
        type: 'speaker_certificate',
        certificateCode: cert.certificate_code,
        recipientName: cert.recipient_name,
        eventId: cert.event_id,
        eventTitle: cert.event_title,
        topicTitle: cert.topic_title,
        eventStartsAt: cert.event_starts_at,
        eventEndsAt: cert.event_ends_at,
        verifyUrl,
      });
    } else {
      setSharePayload({
        type: 'attendance_certificate',
        certificateCode: cert.certificate_code,
        recipientName: cert.recipient_name,
        eventId: cert.event_id,
        eventTitle: cert.event_title,
        eventStartsAt: cert.event_starts_at,
        eventEndsAt: cert.event_ends_at,
        verifyUrl,
      });
    }
  };

  const handleShareRecap = (recap: MyEventRecapSummaryView) => {
    setSharePayload({
      type: 'event_recap',
      eventId: recap.event_id,
      eventTitle: recap.event_title,
      eventStartsAt: recap.event_starts_at,
      eventEndsAt: recap.event_ends_at,
      recipientName: user?.name ?? null,
      roleSummary: recap.summary.role_summary,
      checkedIn: recap.summary.checked_in,
      questionsAskedCount: recap.summary.questions_asked_count,
      talks: recap.summary.talks.map((t) => ({ topicTitle: t.topic_title, role: t.role })),
      badgesEarnedCount: recap.summary.badges_earned.length,
      eventUrl: `/events/${encodeURIComponent(recap.event_id)}`,
      certificateCode: recap.summary.certificate_code,
      certificateVerifyUrl: recap.summary.certificate_code
        ? `/certificates/${encodeURIComponent(recap.summary.certificate_code)}`
        : null,
    });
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
              Manage certificates, event recaps, milestones, achievement badges, co-speaker
              invitations, and calendar subscriptions.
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
            {/* Earned Certificates Collection (`GET /api/v1/me/certificates`) */}
            <MyCertificatesPanel
              certificates={certificates}
              meta={certMeta}
              loading={certsLoading}
              error={certsError}
              roleFilter={certRoleFilter}
              onRoleFilterChange={(role) => {
                setCertRoleFilter(role);
                setCertPage(1);
              }}
              onPageChange={setCertPage}
              onShare={handleShareCertificate}
              onRetry={() => void loadCertificates()}
            />

            {/* Generated Event Recaps Collection (`GET /api/v1/me/recaps`) */}
            <MyRecapsPanel
              recaps={recaps}
              meta={recapMeta}
              loading={recapsLoading}
              error={recapsError}
              onPageChange={setRecapPage}
              onShare={handleShareRecap}
              onRetry={() => void loadRecaps()}
            />

            {/* Community Membership Profile Summary (`P4-F01`) */}
            {user ? (
              <Card data-slot="my-member-profile-summary">
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                  <div>
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-1">
                      <h2 className="section-title ui-m-0">Community member profile</h2>
                      <Badge tone={memberProfile?.public_profile_enabled ? 'ink' : 'neutral'}>
                        {memberProfile?.public_profile_enabled ? 'Public' : 'Private'}
                      </Badge>
                    </div>
                    <p className="ui-m-0 text-sm text-text-muted">
                      {memberProfile?.public_profile_enabled
                        ? 'Your opt-in community profile showcases your chosen talks, badges, and certificates.'
                        : 'Your profile is private by default. Preview it safely or enable public sharing in Account settings.'}
                    </p>
                  </div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Button asChild variant="secondary" size="sm">
                      <Link to={memberProfile?.public_url || `/members/${user.id}`}>
                        <ExternalLink size={14} aria-hidden="true" />
                        <span>
                          {memberProfile?.public_profile_enabled
                            ? 'View public profile'
                            : 'Preview profile'}
                        </span>
                      </Link>
                    </Button>
                    <Button asChild variant="outline" size="sm">
                      <Link to={`${ACCOUNT_PATHS.profile}#member-profile`}>Configure settings</Link>
                    </Button>
                  </div>
                </div>
              </Card>
            ) : null}

            {/* Derived Community Milestones */}
            <Card data-slot="my-milestones-panel">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 mb-4">
                <div>
                  <h2 className="section-title m-0 flex items-center gap-2">
                    <Trophy className="size-5" aria-hidden="true" />
                    Community milestones
                  </h2>
                  <p className="ui-m-0 mt-1 text-sm text-text-muted">
                    Share your attendance and speaking milestones across FCAJ Da Nang events.
                  </p>
                </div>
                <Badge tone="ink">
                  {milestones.filter((m) => m.achieved).length} / {milestones.length} unlocked
                </Badge>
              </div>
              <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2">
                {milestones.map((ms) => (
                  <div
                    key={ms.slug}
                    className={
                      ms.achieved
                        ? 'rounded-md border border-solid border-border-default bg-surface-base p-4 ui-flex ui-flex-col ui-justify-between ui-gap-3'
                        : 'rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-justify-between ui-gap-3'
                    }
                  >
                    <div>
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                        <strong className="text-text-strong">{ms.label}</strong>
                        <Badge tone={ms.achieved ? 'ink' : 'outline'}>
                          {ms.achieved ? ms.metricValue : 'Locked'}
                        </Badge>
                      </div>
                      <p className="ui-m-0 mt-1.5 text-xs text-text-muted">{ms.subtitle}</p>
                    </div>
                    {ms.achieved ? (
                      <div>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            setSharePayload({
                              type: 'community_milestone',
                              milestoneSlug: ms.slug,
                              milestoneLabel: ms.label,
                              metricValue: ms.metricValue,
                              recipientName: user?.name ?? null,
                              achievedAt: ms.achievedAt,
                              subtitle: ms.subtitle,
                              profileUrl:
                                memberProfile?.public_profile_enabled && user
                                  ? `/members/${user.id}`
                                  : '/me/engagement',
                            })
                          }
                        >
                          <Share2 className="size-3.5" aria-hidden="true" />
                          Share card
                        </Button>
                      </div>
                    ) : null}
                  </div>
                ))}
              </div>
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
                    {badge.earned ? (
                      <div className="mt-3">
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            setSharePayload({
                              type: 'earned_badge',
                              badgeSlug: badge.slug,
                              badgeName: badge.name,
                              badgeDescription: badge.description,
                              iconKey: badge.icon_key,
                              recipientName: user?.name ?? null,
                              awardedAt: badge.awarded_at,
                              profileUrl:
                                memberProfile?.public_profile_enabled && user
                                  ? `/members/${user.id}`
                                  : '/me/engagement',
                            })
                          }
                        >
                          <Share2 className="size-3.5" aria-hidden="true" />
                          Share card
                        </Button>
                      </div>
                    ) : null}
                  </ui-card>
                ))}
              </div>
            </Card>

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
                      ) : (
                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                          {inv.status === 'accepted' && inv.submission_status === 'approved' ? (
                            <Button asChild size="sm" variant="secondary">
                              <Link to={`/me/submissions/${encodeURIComponent(inv.submission_id)}`}>
                                View feedback digest
                              </Link>
                            </Button>
                          ) : null}
                          {inv.participation_id ? (
                            <Button asChild size="sm" variant="outline">
                              <Link to={`/me/events/${inv.event_id}`}>View event pass</Link>
                            </Button>
                          ) : null}
                        </div>
                      )}
                    </Card>
                  ))}
                </div>
              )}
            </Card>

            {/* Personal subscribable .ics calendar feed (F36 + P4-F07) */}
            <Card>
              <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                <div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 mb-1">
                    <h2 className="section-title ui-m-0 flex items-center gap-2">
                      <Calendar className="size-5" aria-hidden="true" />
                      Personal .ics calendar subscription
                    </h2>
                    <Badge tone={feed?.has_token ? 'ink' : 'neutral'}>
                      {feed?.has_token ? 'Active' : feed?.revoked_at ? 'Revoked' : 'Not generated'}
                    </Badge>
                  </div>
                  <p className="text-sm text-text-muted ui-m-0">
                    Subscribe in Apple Calendar, Google Calendar, or Outlook to keep your confirmed events and volunteer shifts synced automatically.
                  </p>
                </div>
                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    loading={rotatingFeed}
                    onClick={() => (feed?.has_token ? setRotateConfirmOpen(true) : void handleRotateFeed())}
                  >
                    <RefreshCw className="size-ext-16" aria-hidden="true" />
                    {feed?.has_token ? 'Rotate private URL' : 'Generate private URL'}
                  </Button>
                  {feed?.has_token ? (
                    <Button
                      size="sm"
                      variant="destructive"
                      loading={revokingFeed}
                      onClick={() => setRevokeConfirmOpen(true)}
                    >
                      <Ban className="size-ext-16" aria-hidden="true" />
                      Revoke URL
                    </Button>
                  ) : null}
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => setSubscribeDialogOpen(true)}
                  >
                    <CalendarPlus className="size-ext-16" aria-hidden="true" />
                    {feed?.feed_url ? 'Subscribe in calendar app' : 'Subscribe options'}
                  </Button>
                </div>
              </div>

              {feed?.feed_url ? (
                <div className="mt-4 ui-flex ui-flex-col ui-gap-2 rounded-md border border-border-hairline bg-surface-muted p-3">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <code className="min-w-0 flex-1 break-all text-xs font-mono">{feed.feed_url}</code>
                    <Button type="button" size="sm" variant="secondary" onClick={() => void handleCopyUrl(feed.feed_url!)}>
                      <Copy className="size-ext-16" aria-hidden="true" />
                      Copy URL
                    </Button>
                  </div>
                  <p role="status" aria-live="polite" className="ui-m-0 min-h-4 text-xs text-text-muted">
                    {copyStatus}
                  </p>
                </div>
              ) : feed?.has_token ? (
                <p className="ui-m-0 mt-3 text-sm text-text-subtle">
                  A private feed URL is active (last rotated {feed.rotated_at ? formatEventDateTime(feed.rotated_at) : 'earlier'}
                  {feed.last_fetched_at ? `, last synced ${formatEventDateTime(feed.last_fetched_at)}` : ''}). For security, secret URLs are only displayed immediately after rotation.
                </p>
              ) : (
                <p className="ui-m-0 mt-3 text-sm text-text-subtle">
                  {feed?.revoked_at ? `Previous private URL revoked ${formatEventDateTime(feed.revoked_at)}. ` : ''}
                  Public feed: <code className="font-mono text-xs">{feed?.public_feed_url}</code>
                </p>
              )}

              <div className="mt-4 grid ui-gap-4 border-0 border-t border-solid border-border-hairline pt-4 sm:grid-cols-2">
                <div className="ui-flex ui-items-start ui-gap-3">
                  <input
                    id="cal-include-volunteer-shifts"
                    type="checkbox"
                    checked={feed?.include_volunteer_shifts ?? true}
                    disabled={savingPrefs}
                    aria-describedby="cal-include-volunteer-shifts-hint"
                    className="mt-0.5 size-4 shrink-0 cursor-pointer rounded-sm border border-solid border-border-strong bg-surface-base accent-text-strong focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus-ring disabled:cursor-not-allowed disabled:opacity-50"
                    onChange={(e) =>
                      void handleUpdateFeedPrefs({ include_volunteer_shifts: e.target.checked })
                    }
                  />
                  <div className="ui-flex min-w-0 ui-flex-col gap-1">
                    <label
                      htmlFor="cal-include-volunteer-shifts"
                      className="cursor-pointer text-sm font-medium text-text-strong"
                    >
                      Include approved volunteer shifts
                    </label>
                    <p id="cal-include-volunteer-shifts-hint" className="ui-m-0 text-xs text-text-muted">
                      Sync confirmed volunteer role assignments alongside your event registrations.
                    </p>
                  </div>
                </div>
                <SelectField
                  id="cal-reminder-minutes"
                  label="Default event reminder"
                  hint="Applied as a VALARM alert in your private calendar feed."
                  disabled={savingPrefs}
                  value={feed?.reminder_minutes ? String(feed.reminder_minutes) : ''}
                  onChange={(e) =>
                    void handleUpdateFeedPrefs({ reminder_minutes: parseReminderMinutes(e.target.value) })
                  }
                >
                  {CALENDAR_REMINDER_OPTIONS.map((opt) => (
                    <option key={opt.value || 'none'} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </SelectField>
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

        <ConfirmDialog
          open={revokeConfirmOpen}
          title="Revoke personal calendar URL"
          description="Revoking immediately invalidates your current secret calendar URL across all subscribed apps. Your reminder and volunteer preferences are preserved if you generate a new URL later."
          confirmLabel="Revoke URL"
          destructive
          busy={revokingFeed}
          onConfirm={() => void handleRevokeFeed()}
          onCancel={() => setRevokeConfirmOpen(false)}
        />

        <CalendarSubscribeDialog
          open={subscribeDialogOpen}
          onClose={() => setSubscribeDialogOpen(false)}
          title={feed?.feed_url ? 'Subscribe to your personal calendar' : 'Subscribe to community calendar'}
          calendarName={feed?.feed_url ? 'My FCAJ Events' : 'FCAJ Da Nang Community Events'}
          feedUrl={feed?.feed_url || feed?.public_feed_url || '/api/v1/events/feed.ics'}
          isPrivateFeed={Boolean(feed?.feed_url)}
          allowAlarmQuery={!feed?.feed_url}
        />

        <ShareCardDialog
          open={sharePayload !== null}
          onClose={() => setSharePayload(null)}
          payload={sharePayload}
        />
      </div>
    </AccountFrame>
  );
}
