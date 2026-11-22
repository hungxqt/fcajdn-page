import { Clock3, Download, ExternalLink, MapPin } from 'lucide-react';
import { useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { PublicSpeakerAvatar } from '../speakers/PublicSpeakerAvatar';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card, Badge } from '../ui/Card';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize, formatSessionTimeSlot } from '../../lib/format';
import { extractPresignedDownloadUrl, getProgramSharedSlideDownloadUrl } from '../../lib/submissionFilesApi';
import { toSafeHttpsHref } from '../../lib/validation';
import type { ListResponse, PublicProgramItemView } from '../../types/api';

interface AgendaListProps {
  eventId: string;
  program: ListResponse<PublicProgramItemView> | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
}

export function AgendaList({ eventId, program, loading, error, onRetry }: AgendaListProps) {
  const downloadingRef = useRef(new Set<string>());
  const [downloading, setDownloading] = useState<Set<string>>(new Set());
  const [slideErrors, setSlideErrors] = useState<Record<string, string>>({});

  const downloadSlide = async (item: PublicProgramItemView) => {
    if (downloadingRef.current.has(item.submission_id)) return;
    downloadingRef.current.add(item.submission_id);
    setDownloading(new Set(downloadingRef.current));
    setSlideErrors((current) => ({ ...current, [item.submission_id]: '' }));
    try {
      const response = await getProgramSharedSlideDownloadUrl(eventId, item.submission_id);
      const url = extractPresignedDownloadUrl(response);
      if (!url) throw new Error('The server did not return a presentation materials download link.');
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (downloadError) {
      setSlideErrors((current) => ({
        ...current,
        [item.submission_id]: getFriendlyErrorMessage(downloadError),
      }));
    } finally {
      downloadingRef.current.delete(item.submission_id);
      setDownloading(new Set(downloadingRef.current));
    }
  };

  if (loading && !program) {
    return (
      <div className="ui-flex ui-flex-col ui-gap-4" aria-label="Loading agenda">
        {[0, 1].map((item) => (
          <div key={item} className="h-32 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <Alert tone="destructive">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <span>{error}</span>
          <Button variant="outline" size="sm" onClick={onRetry}>Reload</Button>
        </div>
      </Alert>
    );
  }

  if (!program || program.data.length === 0) {
    return <p className="ui-m-0 text-text-muted">The agenda will be announced soon.</p>;
  }

  return (
    <ol className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-4 p-0" data-slot="agenda-list">
      {program.data.map((item) => {
        const time = item.session_starts_at && item.session_ends_at
          ? formatSessionTimeSlot(item.session_starts_at, item.session_ends_at, true)
          : 'Time not scheduled';
        return (
          <li key={item.submission_id}>
            <Card className="ui-flex ui-flex-col ui-gap-4">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-sm text-text-muted">
                <span className="ui-flex ui-items-center ui-gap-2 font-mono tabular-nums">
                  <Clock3 className="size-ext-16" aria-hidden="true" />{time}
                </span>
                {item.session_room ? (
                  <Badge tone="outline"><MapPin className="size-3" aria-hidden="true" />{item.session_room}</Badge>
                ) : null}
                {item.estimated_duration_minutes ? (
                  <Badge tone="neutral">{item.estimated_duration_minutes} min</Badge>
                ) : null}
              </div>
              <div>
                <h3 className="ui-m-0 break-words text-lg font-semibold tracking-heading text-text-strong">{item.topic_title}</h3>
              </div>
              {(() => {
                const socialLinks = [
                  { key: 'github', label: 'GitHub', href: toSafeHttpsHref(item.speaker.github_url) },
                  { key: 'linkedin', label: 'LinkedIn', href: toSafeHttpsHref(item.speaker.linkedin_url) },
                  { key: 'website', label: 'Website', href: toSafeHttpsHref(item.speaker.website_url) },
                ].filter((link): link is { key: string; label: string; href: string } => Boolean(link.href));
                return (
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
                    <PublicSpeakerAvatar
                      name={item.speaker.name}
                      avatarUrl={item.speaker.avatar_url}
                      size="sm"
                    />
                    <div className="min-w-0">
                      <div className="ui-flex ui-flex-wrap ui-items-baseline ui-gap-2">
                        {item.speaker.has_portfolio ? (
                          <Link
                            to={`/speakers/${encodeURIComponent(item.speaker.id)}`}
                            className="text-sm font-medium text-text-strong no-underline hover:underline"
                          >
                            {item.speaker.name}
                          </Link>
                        ) : (
                          <span className="text-sm font-medium text-text-strong">{item.speaker.name}</span>
                        )}
                        {item.speaker.headline ? (
                          <span className="text-xs text-text-muted">{item.speaker.headline}</span>
                        ) : null}
                      </div>
                      {socialLinks.length > 0 ? (
                        <div className="ui-mt-1 ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
                          {socialLinks.map((link) => (
                            <a
                              key={link.key}
                              href={link.href}
                              target="_blank"
                              rel="noopener noreferrer"
                              className="ui-inline-flex ui-items-center ui-gap-1 rounded-full border border-solid border-border-hairline bg-surface-base px-2 py-0.5 text-xs text-text-strong no-underline hover:border-border-strong hover:underline"
                            >
                              <span>{link.label}</span>
                              <ExternalLink className="size-3" aria-hidden="true" />
                            </a>
                          ))}
                        </div>
                      ) : null}
                    </div>
                  </div>
                );
              })()}
              {item.topic_description ? <SafeMarkdown content={item.topic_description} /> : null}
              {item.tags.length ? (
                <div className="ui-flex ui-flex-wrap ui-gap-2">{item.tags.map((tag) => <Badge key={tag}>#{tag}</Badge>)}</div>
              ) : null}
              {item.shared_slide ? (
                item.shared_slide.can_download ? (
                  <Button
                    variant="outline"
                    size="sm"
                    className="self-start"
                    loading={downloading.has(item.submission_id)}
                    onClick={() => void downloadSlide(item)}
                  >
                    <Download className="size-ext-16" aria-hidden="true" />
                    Download materials ({item.shared_slide.file_kind.toUpperCase()} · {formatFileSize(item.shared_slide.size_bytes)})
                  </Button>
                ) : <p className="ui-m-0 text-sm text-text-muted">Presentation materials are available to confirmed attendees</p>
              ) : null}
              {slideErrors[item.submission_id] ? <Alert tone="destructive">{slideErrors[item.submission_id]}</Alert> : null}
            </Card>
          </li>
        );
      })}
    </ol>
  );
}
