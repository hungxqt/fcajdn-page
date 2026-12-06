import {
  AlertTriangle,
  BookOpen,
  Calendar,
  Camera,
  Code2,
  Download,
  ExternalLink,
  FileText,
  Flag,
  Layers,
  Link2,
  Lock,
  Sparkles,
  UserRound,
  Video,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { formatEventDateTime } from '../../lib/format';
import { toSafeHttpsHref } from '../../lib/validation';
import type { ResourceKind, ResourceLibraryItemView } from '../../types/api';

const KIND_LABELS: Record<ResourceKind, string> = {
  slide: 'Slides',
  recording: 'Recording',
  repo: 'Code repo',
  recap: 'Event recap',
  photo_album: 'Photo album',
  guide: 'Guide',
  external_link: 'Resource link',
};

function renderKindIcon(kind: ResourceKind) {
  switch (kind) {
    case 'slide':
      return <FileText size={12} aria-hidden="true" />;
    case 'recording':
      return <Video size={12} aria-hidden="true" />;
    case 'repo':
      return <Code2 size={12} aria-hidden="true" />;
    case 'recap':
      return <Sparkles size={12} aria-hidden="true" />;
    case 'photo_album':
      return <Camera size={12} aria-hidden="true" />;
    case 'guide':
      return <BookOpen size={12} aria-hidden="true" />;
    case 'external_link':
      return <Link2 size={12} aria-hidden="true" />;
  }
}

export interface ResourceCardProps {
  item: ResourceLibraryItemView;
  downloading?: boolean;
  isAuthenticated: boolean;
  loginNextHref: string;
  onDownloadSlide: (item: ResourceLibraryItemView) => void;
  onTrackAccess: (item: ResourceLibraryItemView) => void;
  onSelectTag?: (tag: string) => void;
  onReport: (item: ResourceLibraryItemView) => void;
}

export function ResourceCard({
  item,
  downloading = false,
  isAuthenticated,
  loginNextHref,
  onDownloadSlide,
  onTrackAccess,
  onSelectTag,
  onReport,
}: ResourceCardProps) {
  const internalPath = item.url && item.url.startsWith('/') ? item.url : null;
  const safeExternalHref = internalPath ? null : toSafeHttpsHref(item.url, 1024);

  return (
    <Card
      className="ui-flex h-full min-w-0 flex-col justify-between gap-4"
      data-slot="resource-card"
    >
      <div className="ui-flex min-w-0 flex-col gap-3">
        <div className="ui-flex flex-wrap items-center justify-between gap-2">
          <div className="ui-flex flex-wrap items-center gap-1.5">
            <Badge tone="neutral">
              {renderKindIcon(item.resource_kind)}
              {KIND_LABELS[item.resource_kind]}
            </Badge>
            {item.is_featured ? <Badge tone="ink">Featured</Badge> : null}
            {item.resource_kind === 'slide' && item.slide_access_tier === 'public_after_event' ? (
              <Badge tone="outline">Public post-event</Badge>
            ) : null}
            {item.resource_kind === 'slide' && item.slide_access_tier === 'participant_only' ? (
              <Badge tone="outline">
                <Lock size={11} aria-hidden="true" />
                Event participants only
              </Badge>
            ) : null}
            {item.health_status === 'needs_review' ? (
              <Badge tone="outline">Under review</Badge>
            ) : null}
          </div>
        </div>

        <h2 className="ui-m-0 break-words text-base font-semibold text-text-strong">
          {item.title}
        </h2>

        {item.health_status === 'outdated' ? (
          <Alert tone="warning">
            <span className="inline-flex items-start gap-1.5 text-xs">
              <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
              <span>This resource may reference an older AWS interface — check linked docs.</span>
            </span>
          </Alert>
        ) : null}

        {item.description ? (
          <p className="ui-m-0 line-clamp-3 break-words text-sm text-text-muted">
            {item.description}
          </p>
        ) : null}

        <dl className="ui-m-0 ui-flex flex-col gap-1.5 text-xs text-text-muted">
          {item.speaker ? (
            <div className="ui-flex min-w-0 items-center gap-1.5">
              <dt className="sr-only">Speaker</dt>
              <UserRound size={13} className="shrink-0" aria-hidden="true" />
              <dd className="ui-m-0 truncate">
                {item.speaker.public_profile_url ? (
                  <Link
                    to={item.speaker.public_profile_url}
                    className="font-medium text-text-default underline-offset-4 hover:underline"
                  >
                    {item.speaker.name}
                  </Link>
                ) : (
                  <span className="font-medium text-text-default">{item.speaker.name}</span>
                )}
              </dd>
            </div>
          ) : null}

          {item.event ? (
            <div className="ui-flex min-w-0 items-center gap-1.5">
              <dt className="sr-only">Event</dt>
              <Calendar size={13} className="shrink-0" aria-hidden="true" />
              <dd className="ui-m-0 truncate">
                <Link
                  to={`/events/${encodeURIComponent(item.event.id)}`}
                  className="text-text-muted underline-offset-4 hover:text-text-strong hover:underline"
                >
                  {item.event.title}
                </Link>
                <span className="ml-1.5 text-text-subtle">
                  · {formatEventDateTime(item.event.starts_at)}
                </span>
              </dd>
            </div>
          ) : null}

          {item.series ? (
            <div className="ui-flex min-w-0 items-center gap-1.5">
              <dt className="sr-only">Series</dt>
              <Layers size={13} className="shrink-0" aria-hidden="true" />
              <dd className="ui-m-0 truncate">
                <Link
                  to={`/series/${encodeURIComponent(item.series.slug)}`}
                  className="text-text-muted underline-offset-4 hover:text-text-strong hover:underline"
                >
                  {item.series.title}
                </Link>
              </dd>
            </div>
          ) : null}
        </dl>

        {item.tags.length > 0 ? (
          <div className="ui-flex flex-wrap gap-1.5" aria-label="Topic tags">
            {item.tags.map((tag) =>
              onSelectTag ? (
                <button
                  key={tag}
                  type="button"
                  onClick={() => onSelectTag(tag)}
                  className="cursor-pointer rounded-md border border-solid border-border-hairline bg-surface-muted px-2 py-0.5 text-xs font-medium text-text-muted transition-colors hover:border-border-default hover:text-text-strong focus-visible:outline-none focus-visible:shadow-focus"
                >
                  #{tag}
                </button>
              ) : (
                <Badge key={tag} tone="outline">
                  #{tag}
                </Badge>
              ),
            )}
          </div>
        ) : null}
      </div>

      <div className="ui-flex flex-wrap items-center justify-between gap-2 border-0 border-t border-solid border-border-hairline pt-3">
        <div className="ui-flex flex-wrap items-center gap-2">
          {item.resource_kind === 'slide' ? (
            item.can_download ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                loading={downloading}
                disabled={downloading}
                onClick={() => onDownloadSlide(item)}
              >
                <Download size={14} aria-hidden="true" />
                Download slides
              </Button>
            ) : isAuthenticated ? (
              <span className="inline-flex items-center gap-1.5 text-xs font-medium text-text-muted">
                <Lock size={13} aria-hidden="true" />
                Confirmed participants only
              </span>
            ) : (
              <Link
                to={loginNextHref}
                className="inline-flex items-center gap-1.5 text-xs font-medium text-text-strong underline underline-offset-4"
              >
                <Lock size={13} aria-hidden="true" />
                Sign in for participant slides
              </Link>
            )
          ) : internalPath ? (
            <Button asChild variant="outline" size="sm">
              <Link to={internalPath} onClick={() => onTrackAccess(item)}>
                {item.resource_kind === 'photo_album' ? 'View photo album' : 'Read event recap'}
              </Link>
            </Button>
          ) : safeExternalHref ? (
            <Button asChild variant="outline" size="sm">
              <a
                href={safeExternalHref}
                target="_blank"
                rel="noopener noreferrer"
                onClick={() => onTrackAccess(item)}
              >
                Open resource
                <ExternalLink size={13} aria-hidden="true" />
              </a>
            </Button>
          ) : null}
        </div>

        <div className="ui-flex items-center gap-2">
          <span className="text-xs tabular-nums text-text-subtle">
            {item.access_count} {item.access_count === 1 ? 'view' : 'views'}
          </span>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            aria-label={`Report issue for ${item.title}`}
            onClick={() => onReport(item)}
          >
            <Flag size={13} aria-hidden="true" />
            <span className="sr-only sm:not-sr-only">Report</span>
          </Button>
        </div>
      </div>
    </Card>
  );
}
