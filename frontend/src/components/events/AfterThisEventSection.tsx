import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  Award,
  BookOpen,
  CalendarCheck,
  Camera,
  CheckCircle2,
  Code2,
  Download,
  ExternalLink,
  FileText,
  HelpCircle,
  MessageSquare,
  RefreshCw,
  Search,
  Share2,
  ShieldCheck,
  Sparkles,
  Video,
} from 'lucide-react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { StatusPill } from '../ui/StatusPill';
import { EventFeedbackPanel } from '../feedback/EventFeedbackPanel';
import { ShareCardDialog } from '../share/ShareCardDialog';
import { EventPhotoGallerySection } from './EventPhotoGallerySection';
import { EventSponsorsSection } from '../sponsors/EventSponsorsSection';
import { useAuth } from '../../context/AuthContext';
import { useEventStream } from '../../hooks/useEventStream';
import {
  ApiError,
  generateMyEventRecap,
  getMyEventRecap,
  issueMyCertificate,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatDateRange, formatEventDateTime, formatFileSize } from '../../lib/format';
import { loginPath } from '../../lib/redirect';
import {
  extractPresignedDownloadUrl,
  getProgramSharedSlideDownloadUrl,
} from '../../lib/submissionFilesApi';
import { RESOURCE_URL_MAX_LENGTH, toSafeHttpsHref } from '../../lib/validation';
import type { ShareCardPayload } from '../../lib/shareCards';
import type {
  CertificateOwnerView,
  EventView,
  ListResponse,
  PublicProgramItemView,
  UserEventRecapView,
  ViewerParticipationView,
} from '../../types/api';

const FEEDBACK_WINDOW_DAYS = 30;
const ORGANIZER_ATTRIBUTION = 'FCAJ Da Nang Organizing Team — AWS First Cloud AI Journey, Da Nang';

export interface AfterThisEventSectionProps {
  event: EventView;
  program: ListResponse<PublicProgramItemView> | null;
  programLoading: boolean;
  programError: string | null;
  onRetryProgram: () => void;
  canAccessFeedback: boolean;
  nowMs: number;
  eventPath: string;
}

function addDaysIso(iso: string, days: number): string | null {
  const parsed = Date.parse(iso);
  if (!Number.isFinite(parsed)) return null;
  return new Date(parsed + days * 24 * 60 * 60 * 1000).toISOString();
}

function CertificateRoleCard({
  title,
  participation,
  eventCompleted,
  issued,
  issuing,
  issueError,
  onIssue,
  onShare,
}: {
  title: string;
  participation: ViewerParticipationView;
  eventCompleted: boolean;
  issued: CertificateOwnerView | null;
  issuing: boolean;
  issueError: string | null;
  onIssue: (participationId: string) => void;
  onShare: () => void;
}) {
  const certRoute = `/me/participations/${encodeURIComponent(participation.participation_id)}/certificate`;

  return (
    <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-3">
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
        <div className="min-w-0">
          <div className="ui-text-sm ui-font-semibold text-text-strong">{title}</div>
          <div className="ui-text-xs text-text-muted mt-1">
            {eventCompleted
              ? 'Eligible participation verified for this completed event.'
              : 'Certificates become available once the event completes.'}
          </div>
        </div>
        <StatusPill tone={eventCompleted ? 'success' : 'warning'}>
          {eventCompleted ? 'Certificate available' : 'Certificate not yet available'}
        </StatusPill>
      </div>

      {issueError ? <Alert tone="destructive">{issueError}</Alert> : null}

      {issued ? (
        <div className="rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-2 ui-text-xs text-text-default ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <span>
            Verification code: <strong className="font-mono">{issued.certificate_code}</strong>
          </span>
          <Link
            to={`/certificates/${encodeURIComponent(issued.certificate_code)}`}
            className="font-medium text-text-strong underline underline-offset-4"
          >
            Verify certificate
          </Link>
        </div>
      ) : null}

      {eventCompleted ? (
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button asChild size="sm">
            <Link to={certRoute}>
              <Award size={15} aria-hidden="true" />
              View &amp; download certificate
            </Link>
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            loading={issuing}
            disabled={issuing}
            onClick={() => onIssue(participation.participation_id)}
          >
            <ShieldCheck size={15} aria-hidden="true" />
            {issued ? 'Refresh verification code' : 'Get verification code'}
          </Button>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            loading={issuing}
            disabled={issuing}
            onClick={onShare}
          >
            <Share2 size={15} aria-hidden="true" />
            Share card
          </Button>
        </div>
      ) : null}
    </div>
  );
}

export function AfterThisEventSection({
  event,
  program,
  programLoading,
  programError,
  onRetryProgram,
  canAccessFeedback,
  nowMs,
  eventPath,
}: AfterThisEventSectionProps) {
  const { user } = useAuth();
  const navigate = useNavigate();
  const { hash } = useLocation();
  const [photosAvailable, setPhotosAvailable] = useState(false);

  useEffect(() => {
    const cleanHash = hash.replace(/^#/, '');
    if (
      ![
        'after-this-event',
        'materials',
        'photos',
        'feedback',
        'certificate',
        'personal-recap',
      ].includes(cleanHash)
    ) {
      return;
    }
    const target = document.getElementById(cleanHash);
    if (target && typeof target.scrollIntoView === 'function') {
      target.scrollIntoView({ behavior: 'auto', block: 'start' });
    }
  }, [hash, programLoading, photosAvailable]);

  const viewer = event.viewer ?? null;
  const attendeeParticipation = viewer?.attendee_participation ?? null;
  const speakerParticipation = viewer?.speaker_participation ?? null;
  const coSpeakerParticipation = viewer?.co_speaker_participation ?? null;

  const isCompleted = event.status === 'completed';
  const eventRecapText = event.recap_markdown?.trim() ?? '';
  const safeEventRecordingHref = toSafeHttpsHref(event.recording_url, RESOURCE_URL_MAX_LENGTH);

  const materialTalks = useMemo(
    () =>
      (program?.data ?? [])
        .map((item) => ({
          item,
          recordingHref: toSafeHttpsHref(item.recording_url, RESOURCE_URL_MAX_LENGTH),
          repoHref: toSafeHttpsHref(item.repo_url, RESOURCE_URL_MAX_LENGTH),
        }))
        .filter((entry) =>
          Boolean(entry.item.shared_slide || entry.recordingHref || entry.repoHref),
        ),
    [program],
  );

  const hasAnyMaterials = Boolean(
    safeEventRecordingHref || eventRecapText || materialTalks.length > 0,
  );

  // Slide download state (`API-75` presigned download URL).
  const [downloadingSlideId, setDownloadingSlideId] = useState<string | null>(null);
  const [slideDownloadError, setSlideDownloadError] = useState<string | null>(null);

  const handleDownloadSlide = async (submissionId: string) => {
    setDownloadingSlideId(submissionId);
    setSlideDownloadError(null);
    try {
      const res = await getProgramSharedSlideDownloadUrl(event.id, submissionId);
      const url = extractPresignedDownloadUrl(res);
      if (!url) {
        throw new Error('The server did not return a download link.');
      }
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setSlideDownloadError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingSlideId(null);
    }
  };

  // Feedback deadline metadata (always respects server 30-day window without leaking any public scores).
  const feedbackClosesIso = addDaysIso(event.ends_at, FEEDBACK_WINDOW_DAYS);
  const feedbackDeadlineExpired = Boolean(
    feedbackClosesIso && nowMs >= Date.parse(feedbackClosesIso),
  );
  const isApprovedSpeakerOrCoSpeaker =
    speakerParticipation?.status === 'approved' || coSpeakerParticipation?.status === 'approved';
  const primarySpeakerSubmissionId =
    speakerParticipation?.submission_id ?? coSpeakerParticipation?.submission_id ?? null;

  // Certificate eligibility & inline issuance state (`API-130`).
  const isRestricted = Boolean(viewer?.self_service_restricted);
  const eligibleAttendanceCert =
    !isRestricted &&
    attendeeParticipation?.status === 'registered' &&
    attendeeParticipation.checked_in
      ? attendeeParticipation
      : null;
  const eligibleSpeakerCert =
    !isRestricted && speakerParticipation?.status === 'approved'
      ? speakerParticipation
      : !isRestricted && coSpeakerParticipation?.status === 'approved'
        ? coSpeakerParticipation
        : null;

  const [issuedCerts, setIssuedCerts] = useState<Record<string, CertificateOwnerView>>({});
  const [issuingCertId, setIssuingCertId] = useState<string | null>(null);
  const [certIssueErrors, setCertIssueErrors] = useState<Record<string, string>>({});
  const [verifyCodeInput, setVerifyCodeInput] = useState('');
  const [verifyCodeError, setVerifyCodeError] = useState<string | null>(null);
  const [shareCardPayload, setShareCardPayload] = useState<ShareCardPayload | null>(null);

  const buildCertificateSharePayload = (cert: CertificateOwnerView): ShareCardPayload => {
    const verifyUrl = `/certificates/${encodeURIComponent(cert.certificate_code)}`;
    return cert.role_kind === 'speaker'
      ? {
          type: 'speaker_certificate',
          certificateCode: cert.certificate_code,
          recipientName: cert.recipient_name,
          eventId: cert.event_id,
          eventTitle: cert.event_title,
          topicTitle: cert.topic_title,
          eventStartsAt: cert.event_starts_at,
          eventEndsAt: cert.event_ends_at,
          verifyUrl,
        }
      : {
          type: 'attendance_certificate',
          certificateCode: cert.certificate_code,
          recipientName: cert.recipient_name,
          eventId: cert.event_id,
          eventTitle: cert.event_title,
          eventStartsAt: cert.event_starts_at,
          eventEndsAt: cert.event_ends_at,
          verifyUrl,
        };
  };

  const handleIssueCertificate = async (
    participationId: string,
  ): Promise<CertificateOwnerView | null> => {
    setIssuingCertId(participationId);
    setCertIssueErrors((prev) => {
      const next = { ...prev };
      delete next[participationId];
      return next;
    });
    try {
      const cert = await issueMyCertificate(participationId);
      setIssuedCerts((prev) => ({ ...prev, [participationId]: cert }));
      return cert;
    } catch (err) {
      setCertIssueErrors((prev) => ({
        ...prev,
        [participationId]: getFriendlyErrorMessage(err),
      }));
      return null;
    } finally {
      setIssuingCertId(null);
    }
  };

  const handleShareCertificate = async (participationId: string) => {
    const existing = issuedCerts[participationId];
    if (existing) {
      setShareCardPayload(buildCertificateSharePayload(existing));
      return;
    }
    const minted = await handleIssueCertificate(participationId);
    if (minted) {
      setShareCardPayload(buildCertificateSharePayload(minted));
    }
  };

  const handleVerifyLookup = (e: FormEvent) => {
    e.preventDefault();
    const cleaned = verifyCodeInput.trim();
    if (!cleaned) {
      setVerifyCodeError('Enter a certificate code to verify.');
      return;
    }
    setVerifyCodeError(null);
    navigate(`/certificates/${encodeURIComponent(cleaned)}`);
  };

  // Personal Recap state (`API` /me/recap).
  const hasRecapParticipation =
    Boolean(user) &&
    !isRestricted &&
    (attendeeParticipation?.status === 'registered' ||
      speakerParticipation?.status === 'approved' ||
      coSpeakerParticipation?.status === 'approved');

  const [recap, setRecap] = useState<UserEventRecapView | null>(null);
  const [recapLoading, setRecapLoading] = useState(false);
  const [recapUnavailable, setRecapUnavailable] = useState(false);
  const [recapError, setRecapError] = useState<string | null>(null);
  const [recapGenerating, setRecapGenerating] = useState(false);
  const recapRef = useRef(recap);
  useEffect(() => {
    recapRef.current = recap;
  }, [recap]);

  const loadPersonalRecap = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!hasRecapParticipation || !isCompleted) {
        setRecap(null);
        setRecapUnavailable(false);
        setRecapError(null);
        setRecapLoading(false);
        return;
      }
      const skipSpinner = silent && recapRef.current !== null;
      if (!skipSpinner) {
        setRecapLoading(true);
        setRecapError(null);
        setRecapUnavailable(false);
      }
      try {
        const res = await getMyEventRecap(event.id, signal);
        if (signal?.aborted) return;
        setRecap(res);
        setRecapUnavailable(false);
        setRecapError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted) return;
        if (err instanceof ApiError && (err.status === 404 || err.code === 'recap_not_found')) {
          setRecap(null);
          setRecapUnavailable(true);
        } else if (!skipSpinner) {
          setRecap(null);
          setRecapError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setRecapLoading(false);
        }
      }
    },
    [event.id, hasRecapParticipation, isCompleted],
  );

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:tickets'],
    enabled: Boolean(hasRecapParticipation && isCompleted),
    onEvent: () => void loadPersonalRecap(undefined, true),
    onResync: () => void loadPersonalRecap(undefined, true),
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${event.id}:detail`],
    enabled: Boolean(hasRecapParticipation && isCompleted),
    onEvent: () => void loadPersonalRecap(undefined, true),
    onResync: () => void loadPersonalRecap(undefined, true),
  });

  useEffect(() => {
    if (!hasRecapParticipation || !isCompleted) return;
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadPersonalRecap(controller.signal);
      }
    });
    return () => controller.abort();
  }, [hasRecapParticipation, isCompleted, loadPersonalRecap]);

  const handleGeneratePersonalRecap = async () => {
    setRecapGenerating(true);
    setRecapError(null);
    try {
      const res = await generateMyEventRecap(event.id);
      setRecap(res);
      setRecapUnavailable(false);
    } catch (err) {
      setRecapError(getFriendlyErrorMessage(err));
    } finally {
      setRecapGenerating(false);
    }
  };

  return (
    <section
      id="after-this-event"
      aria-labelledby="after-this-event-heading"
      data-slot="after-this-event"
      className="ui-flex ui-flex-col ui-gap-5 rounded-md border border-solid border-border-hairline bg-surface-base p-5 sm:p-7"
    >
      <div
        data-slot="after-event-header"
        className="ui-flex ui-flex-col ui-gap-3 border-0 border-b border-solid border-border-hairline pb-4"
      >
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <StatusPill tone={isCompleted ? 'done' : 'info'}>
              {isCompleted ? 'Completed event' : 'Upcoming completion'}
            </StatusPill>
            <h2
              id="after-this-event-heading"
              className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong"
            >
              After this event
            </h2>
          </div>
          <span className="ui-text-xs text-text-subtle">
            {formatDateRange(event.starts_at, event.ends_at)}
          </span>
        </div>

        <p className="ui-m-0 ui-text-sm text-text-muted">
          Access post-event materials, feedback, certificates, and your personal recap for this session
          hosted by {ORGANIZER_ATTRIBUTION}.
        </p>

        <nav aria-label="After this event sections" className="ui-flex ui-flex-wrap ui-gap-2">
          <a
            href="#materials"
            data-slot="after-event-pill"
            className="ui-inline-flex min-h-control-sm ui-items-center ui-gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus"
          >
            <BookOpen size={14} aria-hidden="true" />
            Event Materials
          </a>
          {photosAvailable ? (
            <a
              href="#photos"
              data-slot="after-event-pill"
              className="ui-inline-flex min-h-control-sm ui-items-center ui-gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus"
            >
              <Camera size={14} aria-hidden="true" />
              Photos
            </a>
          ) : null}
          <a
            href="#feedback"
            data-slot="after-event-pill"
            className="ui-inline-flex min-h-control-sm ui-items-center ui-gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus"
          >
            <MessageSquare size={14} aria-hidden="true" />
            Feedback
          </a>
          <a
            href="#certificate"
            data-slot="after-event-pill"
            className="ui-inline-flex min-h-control-sm ui-items-center ui-gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus"
          >
            <Award size={14} aria-hidden="true" />
            Certificate
          </a>
          <a
            href="#personal-recap"
            data-slot="after-event-pill"
            className="ui-inline-flex min-h-control-sm ui-items-center ui-gap-2 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-2 text-xs font-medium text-text-default no-underline transition-colors hover:border-border-default hover:bg-surface-hover focus-visible:outline-none focus-visible:shadow-focus"
          >
            <Sparkles size={14} aria-hidden="true" />
            Personal Recap
          </a>
        </nav>
      </div>

      <EventSponsorsSection eventId={event.id} variant="recap" />

      {/* 1. Event Materials */}
      <article
        id="materials"
        aria-labelledby="after-event-materials-heading"
        data-slot="after-event-materials"
        className="ui-flex ui-flex-col ui-gap-4"
      >
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <h3
            id="after-event-materials-heading"
            className="ui-m-0 text-base font-semibold text-text-strong"
          >
            Event Materials
          </h3>
          {materialTalks.length > 0 ? (
            <Badge tone="neutral">
              {materialTalks.length} {materialTalks.length === 1 ? 'session resource' : 'session resources'}
            </Badge>
          ) : hasAnyMaterials ? (
            <Badge tone="neutral">Event materials available</Badge>
          ) : (
            <Badge tone="outline">Materials unavailable</Badge>
          )}
        </div>

        {slideDownloadError ? <Alert tone="destructive">{slideDownloadError}</Alert> : null}

        {programLoading && !program ? <LoadingState label="Loading event materials…" /> : null}

        {programError ? (
          <Alert
            tone="destructive"
            title="Could not load session materials"
            action={
              <Button size="sm" variant="secondary" onClick={onRetryProgram}>
                Retry
              </Button>
            }
          >
            {programError}
          </Alert>
        ) : null}

        {hasAnyMaterials ? (
          <div className="ui-flex ui-flex-col ui-gap-4" data-slot="event-knowledge-hub">
            <h4 className="ui-m-0 ui-text-sm ui-font-semibold text-text-strong">
              Event recap &amp; recordings
            </h4>

            {safeEventRecordingHref ? (
              <div>
                <a
                  href={safeEventRecordingHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-2 rounded-sm border border-solid border-border-hairline bg-surface-base px-4 py-2 text-sm font-medium text-text-strong no-underline hover:border-border-default hover:underline focus-visible:outline-none focus-visible:shadow-focus"
                >
                  <Video size={16} aria-hidden="true" />
                  Watch event recording
                  <ExternalLink size={14} aria-hidden="true" />
                </a>
              </div>
            ) : null}

            {eventRecapText ? (
              <Card compact>
                <div className="ui-text-xs ui-font-semibold uppercase tracking-wide text-text-muted ui-mb-2">
                  Organizer recap
                </div>
                <SafeMarkdown content={event.recap_markdown!} />
              </Card>
            ) : null}

            {materialTalks.length > 0 ? (
              <Card compact>
                <h5 className="ui-m-0 ui-mb-3 ui-text-sm ui-font-semibold text-text-strong">
                  Session materials
                </h5>
                <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0">
                  {materialTalks.map(({ item, recordingHref, repoHref }) => {
                    const speakerNames = [
                      item.speaker.name,
                      ...(item.co_speakers ?? []).map((cs) => cs.name),
                    ].join(', ');
                    return (
                      <li
                        key={item.submission_id}
                        className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 py-3 first:pt-0 last:pb-0"
                      >
                        <div className="min-w-0">
                          <div className="ui-font-medium text-text-strong">{item.topic_title}</div>
                          <div className="ui-text-xs text-text-subtle">{speakerNames}</div>
                          {item.shared_slide ? (
                            <div className="ui-text-xs text-text-muted mt-1 ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
                              <FileText size={12} aria-hidden="true" />
                              <span>{item.shared_slide.original_filename}</span>
                              <span>·</span>
                              <span>{formatFileSize(item.shared_slide.size_bytes)}</span>
                            </div>
                          ) : null}
                        </div>

                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
                          {item.shared_slide ? (
                            item.shared_slide.can_download ? (
                              <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                loading={downloadingSlideId === item.submission_id}
                                disabled={downloadingSlideId !== null}
                                onClick={() => void handleDownloadSlide(item.submission_id)}
                              >
                                <Download size={14} aria-hidden="true" />
                                Download slides
                              </Button>
                            ) : !user ? (
                              <Link
                                to={loginPath(eventPath)}
                                className="ui-text-xs ui-font-medium text-text-strong underline underline-offset-4"
                              >
                                Sign in to download slides
                              </Link>
                            ) : (
                              <span className="ui-text-xs text-text-subtle">
                                Slides restricted to confirmed participants
                              </span>
                            )
                          ) : null}

                          {recordingHref ? (
                            <a
                              href={recordingHref}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                            >
                              <Video size={14} aria-hidden="true" />
                              Recording
                              <ExternalLink size={12} aria-hidden="true" />
                            </a>
                          ) : null}

                          {repoHref ? (
                            <a
                              href={repoHref}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                            >
                              <Code2 size={14} aria-hidden="true" />
                              Repository
                              <ExternalLink size={12} aria-hidden="true" />
                            </a>
                          ) : null}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              </Card>
            ) : null}
            <div className="ui-flex justify-end">
              <Link
                to={`/resources?event_id=${encodeURIComponent(event.id)}`}
                className="text-xs font-medium text-text-strong underline underline-offset-4 hover:text-text-default"
              >
                Explore more in the Resource Library &rarr;
              </Link>
            </div>
          </div>
        ) : !programLoading && !programError ? (
          <div
            data-slot="after-event-materials-empty"
            className="ui-flex flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4"
          >
            <p className="ui-m-0 ui-text-sm text-text-muted">
              Materials unavailable: The organizer and speakers have not published slides,
              recordings, repository links, or an event recap yet.
            </p>
            <Link
              to={`/resources?event_id=${encodeURIComponent(event.id)}`}
              className="shrink-0 text-xs font-medium text-text-strong underline underline-offset-4 hover:text-text-default"
            >
              Explore more in the Resource Library &rarr;
            </Link>
          </div>
        ) : null}
      </article>

      <EventPhotoGallerySection
        eventId={event.id}
        eventTitle={event.title}
        onAvailabilityChange={setPhotosAvailable}
      />

      {(() => {
        const verifyForm = (withTopDivider: boolean) => (
          <form
            onSubmit={handleVerifyLookup}
            data-slot="verify-cert-form"
            className={`ui-flex ui-flex-col ui-gap-2 ${withTopDivider ? 'border-0 border-t border-solid border-border-hairline pt-4' : ''}`}
            noValidate
          >
            <Label htmlFor={`verify-cert-code-${event.id}`}>Verify a certificate code</Label>
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <div className="min-w-0 flex-1">
                <Input
                  id={`verify-cert-code-${event.id}`}
                  value={verifyCodeInput}
                  onChange={(e) => {
                    setVerifyCodeInput(e.target.value);
                    if (verifyCodeError) setVerifyCodeError(null);
                  }}
                  placeholder="e.g. CERT-2026-..."
                  aria-invalid={Boolean(verifyCodeError) || undefined}
                  aria-describedby={
                    verifyCodeError ? `verify-cert-error-${event.id}` : undefined
                  }
                />
              </div>
              <Button type="submit" size="sm" variant="outline">
                <Search size={14} aria-hidden="true" />
                Verify code
              </Button>
            </div>
            {verifyCodeError ? (
              <span
                id={`verify-cert-error-${event.id}`}
                role="alert"
                className="ui-text-xs text-status-error-text"
              >
                {verifyCodeError}
              </span>
            ) : null}
          </form>
        );

        const feedbackDeadlineBadge = feedbackClosesIso ? (
          feedbackDeadlineExpired ? (
            <StatusPill tone="done">Feedback window closed</StatusPill>
          ) : (
            <Badge tone="outline" className="tabular-nums">
              Feedback deadline: {formatEventDateTime(feedbackClosesIso)}
            </Badge>
          )
        ) : null;

        if (!user) {
          return (
            <div className="grid grid-cols-1 ui-gap-4 lg:grid-cols-2">
              <article
                id="feedback"
                aria-labelledby="after-event-feedback-heading"
                data-slot="after-event-feedback"
                className="min-w-0 ui-flex ui-flex-col justify-between ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-muted p-5"
              >
                <div className="ui-flex ui-flex-col ui-gap-3">
                  <span
                    id="personal-recap"
                    aria-hidden="true"
                    className="sr-only scroll-mt-[calc(var(--layout-header-height)+var(--spacing-4))]"
                  />
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                    <h3
                      id="after-event-feedback-heading"
                      className="ui-m-0 text-base font-semibold text-text-strong"
                    >
                      Participant feedback, certificate &amp; recap
                    </h3>
                    {feedbackDeadlineBadge}
                  </div>
                  <p className="ui-m-0 ui-text-sm text-text-muted">
                    {feedbackDeadlineExpired
                      ? `The 30-day feedback window closed on ${formatEventDateTime(feedbackClosesIso)}. Sign in to view submitted feedback, download your certificate, or generate your Personal Recap.`
                      : 'Sign in to submit feedback, download your Attendance or Speaker Certificate, and generate your Personal Recap covering talks, Q&A, and badges. Ratings are never displayed publicly.'}
                  </p>
                </div>
                <div>
                  <Button asChild size="sm">
                    <Link to={loginPath(eventPath)}>Sign in for feedback, certificate &amp; recap</Link>
                  </Button>
                </div>
              </article>

              <article
                id="certificate"
                aria-labelledby="after-event-certificate-heading"
                data-slot="after-event-certificate"
                className="min-w-0 ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-5"
              >
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                  <h3
                    id="after-event-certificate-heading"
                    className="ui-m-0 text-base font-semibold text-text-strong"
                  >
                    Verify a certificate
                  </h3>
                  <Award size={18} className="text-text-subtle" aria-hidden="true" />
                </div>
                <p className="ui-m-0 ui-text-sm text-text-muted">
                  Anyone can verify an attendance or speaker certificate code without signing in.
                </p>
                {verifyForm(false)}
              </article>
            </div>
          );
        }

        return (
          <>
            {/* 2. Feedback */}
            {canAccessFeedback ? (
              <div className="ui-flex ui-flex-col ui-gap-3" data-slot="after-event-feedback">
                <EventFeedbackPanel
                  eventId={event.id}
                  programItems={program?.data}
                  currentUserId={user?.id ?? null}
                />
              </div>
            ) : (
              <article
                id="feedback"
                aria-labelledby="after-event-feedback-heading"
                data-slot="after-event-feedback"
                className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-5"
              >
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                  <h3
                    id="after-event-feedback-heading"
                    className="ui-m-0 text-base font-semibold text-text-strong"
                  >
                    Feedback
                  </h3>
                  {feedbackDeadlineBadge}
                </div>

                {isApprovedSpeakerOrCoSpeaker ? (
                  <div className="ui-flex ui-flex-col ui-items-start ui-gap-3">
                    <p className="ui-m-0 ui-text-sm text-text-muted">
                      As a speaker, you cannot rate your own talk. You can inspect anonymous aggregate
                      feedback once enough attendee responses are collected.
                    </p>
                    {primarySpeakerSubmissionId ? (
                      <Button asChild size="sm" variant="outline">
                        <Link to={`/me/submissions/${encodeURIComponent(primarySpeakerSubmissionId)}`}>
                          View anonymous talk feedback
                        </Link>
                      </Button>
                    ) : null}
                  </div>
                ) : (
                  <p className="ui-m-0 ui-text-sm text-text-muted">
                    {feedbackDeadlineExpired
                      ? `The 30-day feedback window closed on ${formatEventDateTime(feedbackClosesIso)}. Event and session ratings are open only to confirmed attendees.`
                      : 'Event and session ratings are open only to confirmed attendees on this event.'}
                  </p>
                )}
              </article>
            )}

            {/* 3. Certificate + 4. Personal Recap responsive two-column grid on wide screens */}
            <div className="grid grid-cols-1 ui-gap-4 lg:grid-cols-2">
              {/* 3. Certificate */}
              <article
                id="certificate"
                aria-labelledby="after-event-certificate-heading"
                data-slot="after-event-certificate"
                className="min-w-0 ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5"
              >
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                  <h3
                    id="after-event-certificate-heading"
                    className="ui-m-0 text-base font-semibold text-text-strong"
                  >
                    Certificate
                  </h3>
                  <Award size={18} className="text-text-subtle" aria-hidden="true" />
                </div>

                {eligibleAttendanceCert || eligibleSpeakerCert ? (
                  <div className="ui-flex ui-flex-col ui-gap-3">
                    {eligibleAttendanceCert ? (
                      <CertificateRoleCard
                        title="Attendance Certificate"
                        participation={eligibleAttendanceCert}
                        eventCompleted={isCompleted}
                        issued={issuedCerts[eligibleAttendanceCert.participation_id] ?? null}
                        issuing={issuingCertId === eligibleAttendanceCert.participation_id}
                        issueError={certIssueErrors[eligibleAttendanceCert.participation_id] ?? null}
                        onIssue={(partId) => void handleIssueCertificate(partId)}
                        onShare={() =>
                          void handleShareCertificate(eligibleAttendanceCert.participation_id)
                        }
                      />
                    ) : null}
                    {eligibleSpeakerCert ? (
                      <CertificateRoleCard
                        title="Speaker Certificate"
                        participation={eligibleSpeakerCert}
                        eventCompleted={isCompleted}
                        issued={issuedCerts[eligibleSpeakerCert.participation_id] ?? null}
                        issuing={issuingCertId === eligibleSpeakerCert.participation_id}
                        issueError={certIssueErrors[eligibleSpeakerCert.participation_id] ?? null}
                        onIssue={(partId) => void handleIssueCertificate(partId)}
                        onShare={() => void handleShareCertificate(eligibleSpeakerCert.participation_id)}
                      />
                    ) : null}
                  </div>
                ) : (
                  <div className="ui-flex ui-flex-col ui-items-start ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
                    <StatusPill tone="neutral">Certificate ineligible</StatusPill>
                    <p className="ui-m-0 ui-text-sm text-text-muted">
                      {isRestricted
                        ? 'Your participation on this event is restricted, so certificates are unavailable.'
                        : attendeeParticipation?.status === 'registered' && !attendeeParticipation.checked_in
                          ? 'Attendance certificates require a recorded check-in at the event.'
                          : 'Only checked-in attendees and approved speakers receive a certificate for completed events.'}
                    </p>
                  </div>
                )}

                {verifyForm(true)}
              </article>

              {/* 4. Personal Recap */}
              <article
                id="personal-recap"
                aria-labelledby="after-event-personal-recap-heading"
                data-slot="after-event-personal-recap"
                className="min-w-0 ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5"
              >
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                  <h3
                    id="after-event-personal-recap-heading"
                    className="ui-m-0 text-base font-semibold text-text-strong"
                  >
                    Personal Recap
                  </h3>
                  <Sparkles size={18} className="text-text-subtle" aria-hidden="true" />
                </div>

                {!hasRecapParticipation ? (
                  <div className="ui-flex ui-flex-col ui-items-start ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
                    <StatusPill tone="neutral">Personal Recap unavailable</StatusPill>
                    <p className="ui-m-0 ui-text-sm text-text-muted">
                      {isRestricted
                        ? 'Personal Recap is unavailable while your participation on this event is restricted.'
                        : 'Personal Recap is available to confirmed attendees and approved speakers after the event completes.'}
                    </p>
                  </div>
                ) : recapLoading && !recap ? (
                  <LoadingState label="Loading personal recap…" />
                ) : recapError ? (
                  <Alert
                    tone="destructive"
                    title="Could not load Personal Recap"
                    action={
                      <Button size="sm" variant="secondary" onClick={() => void loadPersonalRecap()}>
                        Retry
                      </Button>
                    }
                  >
                    {recapError}
                  </Alert>
                ) : recapUnavailable || !recap ? (
                  <div className="ui-flex ui-flex-col ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
                    <StatusPill tone="info">Personal Recap unavailable</StatusPill>
                    <p className="ui-m-0 ui-text-sm text-text-muted">
                      Your Personal Recap has not been generated yet. Generate it now to summarize your
                      attendance, sessions, Q&amp;A activity, and badges.
                    </p>
                    <Button
                      type="button"
                      size="sm"
                      loading={recapGenerating}
                      disabled={recapGenerating}
                      onClick={() => void handleGeneratePersonalRecap()}
                    >
                      <Sparkles size={14} aria-hidden="true" />
                      Generate personal recap
                    </Button>
                  </div>
                ) : (
                  <div className="ui-flex ui-flex-col ui-gap-3">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                      <Badge tone="outline">{recap.summary.role_summary}</Badge>
                      <span className="ui-text-xs text-text-subtle">
                        Updated {formatEventDateTime(recap.generated_at)}
                      </span>
                    </div>

                    <dl className="ui-m-0 grid grid-cols-1 gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-3 text-xs sm:grid-cols-2">
                      <div className="ui-flex ui-items-center ui-gap-1.5">
                        <CalendarCheck size={14} className="shrink-0 text-text-muted" aria-hidden="true" />
                        <dt className="font-medium text-text-muted">Attendance:</dt>
                        <dd className="ui-m-0 font-semibold text-text-strong">
                          {recap.summary.checked_in
                            ? recap.summary.checked_in_at
                              ? `Checked in (${formatEventDateTime(recap.summary.checked_in_at)})`
                              : 'Checked in'
                            : 'Not checked in'}
                        </dd>
                      </div>

                      <div className="ui-flex ui-items-center ui-gap-1.5">
                        <HelpCircle size={14} className="shrink-0 text-text-muted" aria-hidden="true" />
                        <dt className="font-medium text-text-muted">Q&amp;A activity:</dt>
                        <dd className="ui-m-0 font-semibold text-text-strong">
                          {recap.summary.questions_asked_count}{' '}
                          {recap.summary.questions_asked_count === 1 ? 'question' : 'questions'} asked
                        </dd>
                      </div>

                      <div className="ui-flex ui-items-center ui-gap-1.5">
                        <CheckCircle2 size={14} className="shrink-0 text-text-muted" aria-hidden="true" />
                        <dt className="font-medium text-text-muted">Feedback:</dt>
                        <dd className="ui-m-0 font-semibold text-text-strong">
                          {recap.summary.feedback_submitted ? 'Submitted' : 'Not yet submitted'}
                        </dd>
                      </div>

                      {recap.summary.certificate_code ? (
                        <div className="ui-flex ui-items-center ui-gap-1.5">
                          <Award size={14} className="shrink-0 text-text-muted" aria-hidden="true" />
                          <dt className="font-medium text-text-muted">Certificate:</dt>
                          <dd className="ui-m-0">
                            <Link
                              to={`/certificates/${encodeURIComponent(recap.summary.certificate_code)}`}
                              className="font-mono font-semibold text-text-strong underline underline-offset-4"
                            >
                              {recap.summary.certificate_code}
                            </Link>
                          </dd>
                        </div>
                      ) : null}
                    </dl>

                    {recap.summary.talks.length > 0 ? (
                      <div className="ui-flex ui-flex-col ui-gap-1.5">
                        <div className="ui-text-xs ui-font-semibold text-text-muted">Your sessions</div>
                        <ul className="ui-m-0 list-none p-0 ui-flex ui-flex-col ui-gap-1">
                          {recap.summary.talks.map((talk) => (
                            <li
                              key={talk.id}
                              className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 rounded-sm border border-solid border-border-hairline px-3 py-1.5 text-xs"
                            >
                              <span className="ui-font-medium text-text-strong">{talk.topic_title}</span>
                              <Badge tone="neutral">{talk.role}</Badge>
                            </li>
                          ))}
                        </ul>
                      </div>
                    ) : null}

                    {recap.summary.badges_earned.length > 0 ? (
                      <div className="ui-flex ui-flex-col ui-gap-1.5">
                        <div className="ui-text-xs ui-font-semibold text-text-muted">
                          Badges &amp; achievements
                        </div>
                        <div className="ui-flex ui-flex-wrap ui-gap-2">
                          {recap.summary.badges_earned.map((badge) => (
                            <Badge key={badge.slug} tone="ink">
                              <Award size={12} aria-hidden="true" />
                              <span>{badge.name}</span>
                            </Badge>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 pt-1">
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        onClick={() =>
                          setShareCardPayload({
                            type: 'event_recap',
                            eventId: event.id,
                            eventTitle: recap.event_title || event.title,
                            eventStartsAt: event.starts_at,
                            eventEndsAt: event.ends_at,
                            recipientName: user?.name ?? null,
                            roleSummary: recap.summary.role_summary,
                            checkedIn: recap.summary.checked_in,
                            questionsAskedCount: recap.summary.questions_asked_count,
                            talks: recap.summary.talks.map((t) => ({
                              topicTitle: t.topic_title,
                              role: t.role,
                            })),
                            badgesEarnedCount: recap.summary.badges_earned.length,
                            eventUrl: `/events/${encodeURIComponent(event.id)}`,
                            certificateCode: recap.summary.certificate_code,
                            certificateVerifyUrl: recap.summary.certificate_code
                              ? `/certificates/${encodeURIComponent(recap.summary.certificate_code)}`
                              : null,
                          })
                        }
                      >
                        <Share2 size={14} aria-hidden="true" />
                        Share recap card
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        loading={recapGenerating}
                        disabled={recapGenerating}
                        onClick={() => void handleGeneratePersonalRecap()}
                      >
                        <RefreshCw size={14} aria-hidden="true" />
                        Refresh recap
                      </Button>
                      <Link
                        to={`/me/events/${encodeURIComponent(event.id)}`}
                        className="ui-text-xs ui-font-medium text-text-strong underline underline-offset-4"
                      >
                        Open full participation view
                      </Link>
                    </div>
                  </div>
                )}
              </article>
            </div>
          </>
        );
      })()}

      <ShareCardDialog
        open={shareCardPayload !== null}
        onClose={() => setShareCardPayload(null)}
        payload={shareCardPayload}
      />
    </section>
  );
}
