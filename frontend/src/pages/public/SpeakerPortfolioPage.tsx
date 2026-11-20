import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { Calendar, Clock, Download, ExternalLink, FileText, MapPin, Mic } from 'lucide-react';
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
import { toSafeHttpsHref } from '../../lib/validation';
import type { SpeakerPortfolioView } from '../../types/api';

export function SpeakerPortfolioPage() {
  const { speakerId } = useParams<{ speakerId: string }>();

  const [portfolio, setPortfolio] = useState<SpeakerPortfolioView | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);

  const pageTitle = portfolio
    ? `Diễn giả: ${portfolio.speaker.name}`
    : notFound
      ? 'Không tìm thấy diễn giả'
      : loadError
        ? 'Hồ sơ diễn giả'
        : null;
  useDocumentTitle(pageTitle, { fallbackTitle: 'Hồ sơ diễn giả' });

  useEffect(() => {
    if (!speakerId) return;
    const controller = new AbortController();
    let active = true;
    Promise.resolve().then(async () => {
      if (!active) return;
      setLoading(true);
      setNotFound(false);
      setLoadError(null);
      try {
        const res = await getSpeakerPortfolio(speakerId, controller.signal);
        if (!active) return;
        setPortfolio(res);
      } catch (err) {
        if (!active || (err instanceof DOMException && err.name === 'AbortError')) return;
        if (err instanceof ApiError && err.status === 404) {
          setNotFound(true);
        } else {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (active) setLoading(false);
      }
    });
    return () => {
      active = false;
      controller.abort();
    };
  }, [speakerId]);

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
      <div className="page-narrow-860">
        <LoadingState label="Đang tải hồ sơ diễn giả..." />
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="page-narrow-860 flex flex-col gap-4">
        <EmptyState
          title="Không tìm thấy hồ sơ diễn giả"
          description="Diễn giả không tồn tại, tài khoản hiện không hoạt động hoặc chưa có bài trình bày công khai."
          action={
            <Link to="/events" className="btn btn-primary">
              Xem danh sách sự kiện
            </Link>
          }
        />
      </div>
    );
  }

  if (loadError || !portfolio) {
    return (
      <div className="page-narrow-860 flex flex-col gap-4">
        <Alert tone="destructive">{loadError ?? 'Không thể tải hồ sơ diễn giả.'}</Alert>
        <div>
          <Link to="/events" className="btn btn-secondary btn-sm">
            ← Quay lại danh sách sự kiện
          </Link>
        </div>
      </div>
    );
  }

  const { speaker, talks, total_talks } = portfolio;
  const socialLinks = [
    { key: 'github', label: 'GitHub', href: toSafeHttpsHref(speaker.github_url) },
    { key: 'linkedin', label: 'LinkedIn', href: toSafeHttpsHref(speaker.linkedin_url) },
    { key: 'website', label: 'Website', href: toSafeHttpsHref(speaker.website_url) },
  ].filter((link): link is { key: string; label: string; href: string } => Boolean(link.href));

  return (
    <div className="page-narrow-860 flex flex-col gap-6">
      <div>
        <Link to="/events" className="text-sm text-subtle link-underline">
          ← Danh sách sự kiện
        </Link>
      </div>

      <Card>
        <div className="speaker-portfolio-hero">
          <PublicSpeakerAvatar name={speaker.name} avatarUrl={speaker.avatar_url} size="lg" />
          <div className="flex-1">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone="neutral">
                <Mic size={12} aria-hidden="true" />
                Diễn giả · {total_talks} bài trình bày
              </Badge>
            </div>
            <h1 className="page-title mt-2">{speaker.name}</h1>
            {speaker.headline ? (
              <p className="page-subtitle mt-1">{speaker.headline}</p>
            ) : null}

            {socialLinks.length > 0 ? (
              <div className="speaker-links-row mt-3">
                {socialLinks.map((link) => (
                  <a
                    key={link.key}
                    href={link.href}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="speaker-link-pill"
                  >
                    {link.label}
                    <ExternalLink size={12} aria-hidden="true" />
                  </a>
                ))}
              </div>
            ) : null}
          </div>
        </div>

        {speaker.bio ? (
          <div className="mt-5">
            <h2 className="section-title">Giới thiệu</h2>
            <p className="pre-line m-0 text-sm text-secondary">{speaker.bio}</p>
          </div>
        ) : null}
      </Card>

      {downloadError ? <Alert tone="destructive">{downloadError}</Alert> : null}

      <section aria-labelledby="speaker-talks-heading" className="flex flex-col gap-4">
        <h2 id="speaker-talks-heading" className="section-title m-0">
          Các bài trình bày công khai ({total_talks})
        </h2>

        {talks.map((talk) => {
          const slotLabel = formatSessionTimeSlot(
            talk.session_starts_at,
            talk.session_ends_at,
            true,
          );
          const slide = talk.shared_slide;
          return (
            <Card key={talk.submission_id}>
              <div className="flex items-start justify-between gap-3 flex-wrap">
                <div>
                  <div className="flex items-center gap-2 flex-wrap">
                    <Badge tone={talk.event.status === 'completed' ? 'neutral' : 'ink'}>
                      {talk.event.status === 'completed' ? 'Đã diễn ra' : 'Đang công bố'}
                    </Badge>
                    <Badge tone="outline">{locationTypeLabel(talk.event.location_type)}</Badge>
                    {talk.estimated_duration_minutes ? (
                      <Badge tone="outline" className="tabular-nums">
                        <Clock size={12} aria-hidden="true" />
                        {talk.estimated_duration_minutes} phút
                      </Badge>
                    ) : null}
                  </div>
                  <h3 className="program-item-title mt-2">{talk.topic_title}</h3>
                  <div className="text-sm text-subtle mt-1">
                    Sự kiện:{' '}
                    <Link
                      to={`/events/${encodeURIComponent(talk.event.id)}`}
                      className="link-underline font-medium"
                    >
                      {talk.event.title}
                    </Link>{' '}
                    · {formatEventDateTime(talk.event.starts_at)}
                  </div>
                </div>
              </div>

              <div className="speaker-portfolio-meta mt-3">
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
                <div className="tag-list mt-3">
                  {talk.tags.map((tag) => (
                    <span key={tag} className="badge badge-outline">
                      {tag}
                    </span>
                  ))}
                </div>
              ) : null}

              {slide ? (
                <div className="program-slide-row mt-4">
                  <div className="flex items-center gap-2 text-sm">
                    <FileText size={15} aria-hidden="true" />
                    <span className="font-medium">{slide.original_filename}</span>
                    <span className="text-xs text-subtle tabular-nums">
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
                      Tải slide
                    </Button>
                  ) : (
                    <Link
                      to={`/events/${encodeURIComponent(talk.event.id)}`}
                      className="text-xs text-subtle link-underline"
                    >
                      Xem chi tiết sự kiện để tải slide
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
