import { useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { Clock, Download, ExternalLink, FileText, MapPin } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  displayDayInVietnamTime,
  formatFileSize,
  formatSessionTimeSlot,
} from '../../lib/format';
import {
  extractPresignedDownloadUrl,
  getProgramSharedSlideDownloadUrl,
} from '../../lib/submissionFilesApi';
import { toSafeHttpsHref } from '../../lib/validation';
import type { ListResponse, PublicProgramItemView } from '../../types/api';
import { PublicSpeakerAvatar } from '../speakers/PublicSpeakerAvatar';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { SafeMarkdown } from '../ui/SafeMarkdown';

export function ProgramTab({
  eventId,
  eventStartsAt,
  eventEndsAt,
  program,
  loading,
  error,
  onPageChange,
}: {
  eventId?: string;
  eventStartsAt?: string | null;
  eventEndsAt?: string | null;
  program: ListResponse<PublicProgramItemView> | null;
  loading: boolean;
  error: string | null;
  onPageChange: (page: number) => void;
}) {
  const { t } = useI18n();
  const downloadingIdsRef = useRef<Set<string>>(new Set());
  const [downloadingIds, setDownloadingIds] = useState<Set<string>>(() => new Set());
  const [slideErrors, setSlideErrors] = useState<Record<string, string>>({});

  if (loading && !program) {
    return <LoadingState label={t('pub.program.loading')} />;
  }

  if (error) {
    return <Alert tone="destructive">{error}</Alert>;
  }

  if (!program || program.data.length === 0) {
    return (
      <EmptyState
        title={t('pub.program.emptyTitle')}
        description={t('pub.program.emptyDesc')}
      />
    );
  }

  const eventStartDay = displayDayInVietnamTime(eventStartsAt);
  const eventEndDay = displayDayInVietnamTime(eventEndsAt);
  const scheduledSessionDays = new Set<string>();
  for (const item of program.data) {
    const day = displayDayInVietnamTime(item.session_starts_at);
    if (day) scheduledSessionDays.add(day);
  }
  const showDateInSlot =
    Boolean(eventStartDay && eventEndDay && eventStartDay !== eventEndDay) ||
    scheduledSessionDays.size > 1;

  const scheduledItems = program.data.filter((item) =>
    Boolean(item.session_starts_at && item.session_ends_at),
  );
  const unscheduledItems = program.data.filter(
    (item) => !(item.session_starts_at && item.session_ends_at),
  );

  const handleDownloadSlide = async (item: PublicProgramItemView) => {
    if (!eventId) return;
    if (downloadingIdsRef.current.has(item.submission_id)) return;

    downloadingIdsRef.current.add(item.submission_id);
    setDownloadingIds((prev) => {
      const next = new Set(prev);
      next.add(item.submission_id);
      return next;
    });
    setSlideErrors((prev) => {
      if (!(item.submission_id in prev)) return prev;
      const next = { ...prev };
      delete next[item.submission_id];
      return next;
    });

    try {
      const res = await getProgramSharedSlideDownloadUrl(eventId, item.submission_id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) {
        throw new Error(t('pub.program.missingSlideUrl'));
      }
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setSlideErrors((prev) => ({
        ...prev,
        [item.submission_id]: getFriendlyErrorMessage(err),
      }));
    } finally {
      downloadingIdsRef.current.delete(item.submission_id);
      setDownloadingIds((prev) => {
        const next = new Set(prev);
        next.delete(item.submission_id);
        return next;
      });
    }
  };

  const renderProgramCard = (item: PublicProgramItemView, isScheduled: boolean) => {
    const slotText = isScheduled
      ? formatSessionTimeSlot(item.session_starts_at, item.session_ends_at, showDateInSlot)
      : null;
    const sharedSlide = item.shared_slide ?? null;
    const slideError = slideErrors[item.submission_id];

    return (
      <Card key={item.submission_id}>
        <div className="program-slot-header">
          {slotText ? (
            <span className="program-slot-time">
              <Clock size={13} aria-hidden="true" />
              {slotText}
            </span>
          ) : (
            <Badge tone="outline">{t('pub.program.unscheduledBadge')}</Badge>
          )}

          {item.session_room ? (
            <Badge tone="neutral">
              <MapPin size={12} aria-hidden="true" />
              {item.session_room}
            </Badge>
          ) : null}

          {item.estimated_duration_minutes ? (
            <Badge tone="outline" className="tabular-nums">
              <Clock size={12} aria-hidden="true" />
              {t('pub.program.durationMinutes', { minutes: item.estimated_duration_minutes })}
            </Badge>
          ) : null}
        </div>

        <div className="flex items-start justify-between gap-3 flex-wrap">
          <div>
            <h3 className="program-item-title">{item.topic_title}</h3>
            <div className="flex items-center gap-3 mt-2 text-sm font-medium flex-wrap">
              <PublicSpeakerAvatar
                name={item.speaker.name}
                avatarUrl={item.speaker.avatar_url}
                size="sm"
              />
              <div>
                {item.speaker.has_portfolio ? (
                  <Link
                    to={`/speakers/${encodeURIComponent(item.speaker.id)}`}
                    className="link-underline"
                  >
                    {item.speaker.name}
                  </Link>
                ) : (
                  <span>{item.speaker.name}</span>
                )}
                {item.speaker.headline ? (
                  <div className="text-xs text-subtle">{item.speaker.headline}</div>
                ) : null}
              </div>
              {(() => {
                const links = [
                  { key: 'github', label: 'GitHub', href: toSafeHttpsHref(item.speaker.github_url) },
                  { key: 'linkedin', label: 'LinkedIn', href: toSafeHttpsHref(item.speaker.linkedin_url) },
                  { key: 'website', label: 'Website', href: toSafeHttpsHref(item.speaker.website_url) },
                ].filter((l): l is { key: string; label: string; href: string } => Boolean(l.href));
                return links.length > 0 ? (
                  <div className="speaker-links-row">
                    {links.map((l) => (
                      <a
                        key={l.key}
                        href={l.href}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="speaker-link-pill"
                      >
                        {l.label}
                        <ExternalLink size={11} aria-hidden="true" />
                      </a>
                    ))}
                  </div>
                ) : null;
              })()}
            </div>
          </div>
        </div>

        {item.topic_description ? (
          <SafeMarkdown content={item.topic_description} className="mt-3" />
        ) : null}

        {item.speaker.bio ? (
          <div className="mt-3 text-sm text-subtle program-speaker-bio">
            <span className="font-medium text-secondary">{t('pub.program.speakerBioPrefix')} </span>
            {item.speaker.bio}
          </div>
        ) : null}

        {item.tags.length > 0 ? (
          <div className="tag-list mt-3">
            {item.tags.map((tag) => (
              <Badge key={tag} tone="outline">
                #{tag}
              </Badge>
            ))}
          </div>
        ) : null}

        {sharedSlide ? (
          <div className="program-slide-bar">
            {sharedSlide.can_download ? (
              <Button
                variant="outline"
                size="sm"
                loading={downloadingIds.has(item.submission_id)}
                disabled={!eventId}
                onClick={() => handleDownloadSlide(item)}
              >
                <Download size={14} aria-hidden="true" />
                {t('pub.program.downloadSlideLabel', {
                  kind: sharedSlide.file_kind.toUpperCase(),
                  size: formatFileSize(sharedSlide.size_bytes),
                })}
              </Button>
            ) : (
              <Badge tone="neutral">
                <FileText size={12} aria-hidden="true" />
                {t('pub.program.slideConfirmedOnlyBadge')}
              </Badge>
            )}
          </div>
        ) : null}

        {slideError ? (
          <Alert tone="destructive" className="mt-3">
            {slideError}
          </Alert>
        ) : null}
      </Card>
    );
  };

  return (
    <div>
      {scheduledItems.length > 0 ? (
        <>
          <ol className="program-timeline">
            {scheduledItems.map((item) => (
              <li key={item.submission_id} className="program-timeline-item">
                {renderProgramCard(item, true)}
              </li>
            ))}
          </ol>

          {unscheduledItems.length > 0 ? (
            <div className="program-unscheduled-section">
              <h3 className="program-section-label">{t('pub.program.unscheduledSectionHeading')}</h3>
              {unscheduledItems.map((item) => renderProgramCard(item, false))}
            </div>
          ) : null}
        </>
      ) : (
        <div className="flex flex-col gap-4">
          {unscheduledItems.map((item) => renderProgramCard(item, false))}
        </div>
      )}

      <Pagination meta={program.meta} onPageChange={onPageChange} />
    </div>
  );
}
