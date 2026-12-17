import { profileLinkHref } from '../../lib/profileLinks';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Calendar, Clock, Code2, Download, ExternalLink, FileText, MapPin, Mic, Video } from 'lucide-react';
import { PublicSpeakerAvatar } from '../../components/speakers/PublicSpeakerAvatar';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { ApiError, getSpeakerPortfolio } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  formatEventDateTime,
  formatFileSize,
  formatSessionTimeSlot,
  locationTypeLabel,
} from '../../lib/format';
import { getProgramSharedSlideDownloadUrl } from '../../lib/submissionFilesApi';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { RESOURCE_URL_MAX_LENGTH, toSafeHttpsHref } from '../../lib/validation';
import type { SpeakerPortfolioView } from '../../types/api';

export function SpeakerPortfolioPage() {
  const { speakerId } = useParams<{ speakerId: string }>();

  const [portfolio, setPortfolio] = useState<SpeakerPortfolioView | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const portfolioRef = useRef(portfolio);
  useEffect(() => {
    portfolioRef.current = portfolio;
  }, [portfolio]);

  const pageTitle = portfolio
    ? `Speaker: ${portfolio.speaker.name}`
    : notFound
      ? 'Speaker not found'
      : loadError
        ? 'Speaker portfolio'
        : null;
  useDocumentTitle(pageTitle, { fallbackTitle: 'Speaker portfolio' });

  const loadPortfolio = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!speakerId) return;
      const skipSpinner = silent && portfolioRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setNotFound(false);
        setLoadError(null);
      }
      try {
        const res = await getSpeakerPortfolio(speakerId, signal);
        if (signal?.aborted) return;
        setPortfolio(res);
        setNotFound(false);
        setLoadError(null);
      } catch (err) {
        if (signal?.aborted || (err instanceof DOMException && err.name === 'AbortError')) return;
        if (err instanceof ApiError && err.status === 404) {
          setNotFound(true);
        } else if (!skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) setLoading(false);
      }
    },
    [speakerId],
  );

  useEffect(() => {
    if (!speakerId) return;
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadPortfolio(controller.signal, false);
      }
    });
    return () => {
      controller.abort();
    };
  }, [speakerId, loadPortfolio]);

  const resolvedSpeakerId = portfolio?.speaker?.id ?? speakerId ?? '';

  useEventStream({
    module: 'realtime.community',
    topics: resolvedSpeakerId ? [`member:${resolvedSpeakerId}`] : [],
    enabled: Boolean(resolvedSpeakerId),
    onEvent: () => void loadPortfolio(undefined, true),
    onResync: () => void loadPortfolio(undefined, true),
  });

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    enabled: Boolean(resolvedSpeakerId),
    onEvent: () => void loadPortfolio(undefined, true),
    onResync: () => void loadPortfolio(undefined, true),
  });

  const handleDownloadSlide = async (eventId: string, submissionId: string) => {
    setDownloadingId(submissionId);
    setDownloadError(null);
    try {
      const { url } = await getProgramSharedSlideDownloadUrl(eventId, submissionId);
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setDownloadError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingId(null);
    }
  };

  if (loading) {
    return (
      <div className="mx-auto w-full max-w-(--layout-reading-max)">
        <LoadingState label="Loading speaker portfolio…" />
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4">
        <EmptyState
          title="Speaker profile not found"
          description="This speaker account does not exist or has no approved public talks yet."
          action={
            <Button asChild>
              <Link to="/events">Browse events</Link>
            </Button>
          }
        />
      </div>
    );
  }

  if (loadError || !portfolio) {
    return (
      <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4">
        <Alert tone="destructive">{loadError ?? 'Could not load speaker portfolio.'}</Alert>
        <div>
          <Button asChild variant="secondary" size="sm">
            <Link to="/events">Back to events</Link>
          </Button>
        </div>
      </div>
    );
  }

  const { speaker, talks, total_talks } = portfolio;
  const socialLinks = [
    { key: 'github', label: 'GitHub', href: toSafeHttpsHref(speaker.github_url) },
    { key: 'linkedin', label: 'LinkedIn', href: profileLinkHref('linkedin', speaker.linkedin_url) },
    { key: 'website', label: 'Website', href: toSafeHttpsHref(speaker.website_url) },
  ].filter((link): link is { key: string; label: string; href: string } => Boolean(link.href));

  return (
    <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-6">
      <div>
        <Link to="/events" className="text-sm text-text-subtle underline underline-offset-4 hover:text-text-strong">
          &larr; Back to events
        </Link>
      </div>

      <Card>
        <div className="flex flex-wrap items-start gap-5">
          <PublicSpeakerAvatar name={speaker.name} avatarUrl={speaker.avatar_url} size="lg" />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Badge tone="neutral">
                <Mic size={12} aria-hidden="true" />
                {total_talks} {total_talks === 1 ? 'public talk' : 'public talks'}
              </Badge>
              {portfolio.public_member_profile_url ? (
                <Button asChild variant="secondary" size="sm">
                  <Link to={portfolio.public_member_profile_url}>View full community profile</Link>
                </Button>
              ) : null}
            </div>
            <h1 className="page-title mt-2">{speaker.name}</h1>
            {speaker.headline ? (
              <p className="page-subtitle mt-1">{speaker.headline}</p>
            ) : null}

            {socialLinks.length > 0 ? (
              <div className="mt-3 flex flex-wrap items-center gap-2">
                {socialLinks.map((link) => (
                  <a
                    key={link.key}
                    href={link.href}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex items-center gap-1.5 rounded-full border border-solid border-border-hairline bg-surface-base px-2.5 py-1 text-xs font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
                  >
                    <span>{link.label}</span>
                    <ExternalLink size={12} aria-hidden="true" />
                  </a>
                ))}
              </div>
            ) : null}
          </div>
        </div>

        {speaker.bio ? (
          <div className="mt-5">
            <h2 className="section-title">Bio</h2>
            <p className="m-0 whitespace-pre-line text-sm text-text-muted">{speaker.bio}</p>
          </div>
        ) : null}
      </Card>

      {downloadError ? <Alert tone="destructive">{downloadError}</Alert> : null}

      <section aria-labelledby="speaker-talks-heading" className="flex flex-col gap-4">
        <h2 id="speaker-talks-heading" className="section-title m-0">
          Public sessions ({total_talks})
        </h2>

        {talks.map((talk) => {
          const slotLabel = formatSessionTimeSlot(
            talk.session_starts_at,
            talk.session_ends_at,
            true,
          );
          const slide = talk.shared_slide;
          const safeRecordingHref = toSafeHttpsHref(talk.recording_url, RESOURCE_URL_MAX_LENGTH);
          const safeRepoHref = toSafeHttpsHref(talk.repo_url, RESOURCE_URL_MAX_LENGTH);
          return (
            <Card key={talk.submission_id}>
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div>
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={talk.event.status === 'completed' ? 'neutral' : 'ink'}>
                      {talk.event.status === 'completed' ? 'Completed' : 'Published'}
                    </Badge>
                    <Badge tone="outline">{locationTypeLabel(talk.event.location_type)}</Badge>
                    {talk.estimated_duration_minutes ? (
                      <Badge tone="outline" className="tabular-nums">
                        <Clock size={12} aria-hidden="true" />
                        {talk.estimated_duration_minutes} min
                      </Badge>
                    ) : null}
                  </div>
                  <h3 className="mt-2 m-0 text-lg font-semibold text-text-strong">
                    {talk.topic_title}
                  </h3>
                  <div className="mt-1 text-sm text-text-subtle">
                    Event:{' '}
                    <Link
                      to={`/events/${encodeURIComponent(talk.event.id)}`}
                      className="font-medium text-text-strong underline underline-offset-4"
                    >
                      {talk.event.title}
                    </Link>{' '}
                    · {formatEventDateTime(talk.event.starts_at)}
                  </div>
                </div>
              </div>

              <div className="mt-3 flex flex-wrap items-center gap-2">
                {slotLabel ? (
                  <Badge tone="neutral" className="tabular-nums">
                    <Calendar size={12} aria-hidden="true" />
                    {slotLabel}
                  </Badge>
                ) : null}
                {talk.session_room ? (
                  <Badge tone="outline">
                    <MapPin size={12} aria-hidden="true" />
                    {talk.session_room}
                  </Badge>
                ) : null}
                {talk.event.venue_name && !talk.session_room ? (
                  <Badge tone="outline">
                    <MapPin size={12} aria-hidden="true" />
                    {talk.event.venue_name}
                  </Badge>
                ) : null}
              </div>

              {talk.topic_description ? (
                <div className="mt-3 text-sm">
                  <SafeMarkdown content={talk.topic_description} />
                </div>
              ) : null}

              {talk.tags.length > 0 ? (
                <div className="mt-3 flex flex-wrap gap-2">
                  {talk.tags.map((tag) => (
                    <Badge key={tag} tone="outline">
                      #{tag}
                    </Badge>
                  ))}
                </div>
              ) : null}

              {safeRecordingHref || safeRepoHref ? (
                <div className="mt-4 flex flex-wrap items-center gap-3">
                  {safeRecordingHref ? (
                    <a
                      href={safeRecordingHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-1.5 rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-1.5 text-sm font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
                    >
                      <Video size={14} aria-hidden="true" />
                      Watch recording
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ) : null}
                  {safeRepoHref ? (
                    <a
                      href={safeRepoHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-1.5 rounded-sm border border-solid border-border-hairline bg-surface-base px-3 py-1.5 text-sm font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
                    >
                      <Code2 size={14} aria-hidden="true" />
                      View repository
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ) : null}
                </div>
              ) : null}

              {slide ? (
                <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-sm border border-solid border-border-hairline bg-surface-subtle px-3 py-2">
                  <div className="flex items-center gap-2 text-sm">
                    <FileText size={15} aria-hidden="true" />
                    <span className="font-medium">{slide.original_filename}</span>
                    <span className="text-xs text-text-subtle tabular-nums">
                      ({slide.file_kind.toUpperCase()} · {formatFileSize(slide.size_bytes)})
                    </span>
                  </div>
                  {slide.can_download ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      loading={downloadingId === talk.submission_id}
                      disabled={downloadingId !== null}
                      onClick={() => handleDownloadSlide(talk.event.id, talk.submission_id)}
                    >
                      <Download size={14} aria-hidden="true" />
                      Download slides
                    </Button>
                  ) : (
                    <Link
                      to={`/events/${encodeURIComponent(talk.event.id)}`}
                      className="text-xs text-text-subtle underline underline-offset-4"
                    >
                      View event for slide access
                    </Link>
                  )}
                </div>
              ) : null}
            </Card>
          );
        })}
      </section>
    </div>
  );
}
