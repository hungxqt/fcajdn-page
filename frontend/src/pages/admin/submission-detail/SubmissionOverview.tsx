import { profileLinkForReview } from '../../../lib/profileLinks';
import type { ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { Clock, Download, ExternalLink, FileText } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { SafeMarkdown } from '../../../components/ui/SafeMarkdown';
import {
  formatEventDateTime,
  formatFileSize,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../../lib/format';
import { toSafeHttpsHref } from '../../../lib/validation';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionOverview({
  controller: c,
  derived: d,
  children,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
  children?: ReactNode;
}) {
  const { submission, actionError, actionSuccess, downloadUrl, downloadingSlide, handleDownloadSlide } = c;
  const { effective, isEventPublished, isPendingOrRevision, isSelfSubmission } = d;
  if (!submission) return null;
  const defaultBio = submission.applicant.bio?.trim();

  return (
    <>
    {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
    {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

    {isPendingOrRevision && submission.event.status === 'completed' ? (
      <Alert tone="info" title="Event has ended. Review is not possible">
        This proposal is still pending, but the event has ended (effective status:{' '}
        <strong>{submissionStatusLabel(effective)}</strong>), so it cannot be approved,
        sent back for changes, or rejected. The attached slide file (if still within the retention period) can still be
        downloaded.
      </Alert>
    ) : isPendingOrRevision && submission.event.status === 'cancelled' ? (
      <Alert tone="warning" title="Event was canceled. Review is not possible">
        The event was canceled (effective status:{' '}
        <strong>{submissionStatusLabel(effective)}</strong>), so this proposal can no longer be reviewed.
        The attached slide file (if still within the retention period) can still be downloaded.
      </Alert>
    ) : null}

    {isSelfSubmission && isEventPublished && d.isModeratableStatus ? (
      <Alert tone="warning" title="Self-review is not allowed">
        You authored this proposal, so you cannot approve, request changes to, reject, or revoke it.
        Ask another admin to handle moderation.
      </Alert>
    ) : null}

    {submission.has_checked_in && d.isModeratableStatus ? (
      <Alert tone="info" title="Speaker has already checked in">
        Because this speaker has checked in at the event, Reject and Revoke actions are locked.
      </Alert>
    ) : null}

    <Card>
      <div className="flex items-start justify-between gap-4 flex-wrap">
        <div>
          <div className="flex items-center gap-2 flex-wrap">
            <Badge tone={submissionStatusBadgeTone(effective)}>
              {submissionStatusLabel(effective)}
            </Badge>
            {submission.has_checked_in ? <Badge tone="ink">Checked in</Badge> : null}
            {submission.active_restriction?.status === 'active' ? (
              <Badge tone="destructive">Self-service restricted</Badge>
            ) : null}
            {submission.estimated_duration_minutes ? (
              <Badge tone="outline" className="tabular-nums">
                <Clock size={12} aria-hidden="true" />
                {submission.estimated_duration_minutes} min
              </Badge>
            ) : null}
          </div>
          <h1 className="page-title mt-3 wrap-anywhere">{submission.topic_title}</h1>
          <p className="page-subtitle">
            <Link to={`/admin/events/${submission.event.id}`} className="font-semibold link-underline">
              {submission.event.title}
            </Link>
            {' · Starts '}
            {formatEventDateTime(submission.event.starts_at)}
          </p>
        </div>
      </div>

      <hr className="divider" />

      {children ? (
        <>
          {children}
          <hr className="divider" />
        </>
      ) : null}

      <aside aria-label={`Applicant ${submission.applicant.name}`} className="grid-2">
        <div className="min-w-0 wrap-anywhere">
          <div className="text-xs font-semibold text-subtle uppercase">Speaker applicant</div>
          <div className="font-semibold mt-1">{submission.applicant.name}</div>
          <div className="text-sm text-muted">{submission.applicant.email}</div>
          {submission.applicant.headline ? (
            <div className="text-sm text-subtle mt-1">{submission.applicant.headline}</div>
          ) : null}
          {(() => {
            const linkedin = profileLinkForReview(
              'linkedin', submission.applicant.linkedin_url, submission.applicant.invalid_linkedin_url,
            );
            const links = [
              { key: 'github', label: 'GitHub', href: toSafeHttpsHref(submission.applicant.github_url) },
              { key: 'linkedin', label: 'LinkedIn', href: linkedin.href },
              { key: 'website', label: 'Website', href: toSafeHttpsHref(submission.applicant.website_url) },
            ].filter((item): item is { key: string; label: string; href: string } => Boolean(item.href));
            if (links.length === 0 && !linkedin.invalid) return null;
            return (
              <div className="mt-2 flex flex-wrap items-center gap-2">
                {linkedin.invalid ? <span className="text-xs font-medium text-text-muted">Invalid LinkedIn link</span> : null}
                {links.map((item) => (
                  <a
                    key={item.key}
                    href={item.href}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex items-center gap-1 rounded-full border border-solid border-border-hairline bg-surface-base px-2.5 py-0.5 text-xs font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
                  >
                    <span>{item.label}</span>
                    <ExternalLink size={12} aria-hidden="true" />
                  </a>
                ))}
              </div>
            );
          })()}
        </div>
        <div className="text-xs text-subtle tabular-nums">
          <div>
            Submitted at: <time dateTime={submission.submitted_at}>{formatEventDateTime(submission.submitted_at)}</time>
          </div>
          <div className="mt-1">Updated: {formatEventDateTime(submission.updated_at)}</div>
        </div>
      </aside>

      <div className="flex flex-col gap-4 mt-5">
        <div>
          <div className="text-xs font-semibold text-subtle uppercase">Topic description</div>
          {submission.topic_description ? (
            <SafeMarkdown content={submission.topic_description} className="mt-1" />
          ) : (
            <p className="mt-1 text-muted m-0">No description.</p>
          )}
        </div>

        <div>
          <div className="text-xs font-semibold text-subtle uppercase">Speaker bio (talk proposal)</div>
          <p className="mt-1 pre-line m-0">
            {submission.speaker_bio || 'Not provided.'}
          </p>
          {defaultBio && defaultBio !== submission.speaker_bio?.trim() ? (
            <div className="mt-3">
              <div className="text-xs font-semibold text-subtle uppercase">Default speaker profile bio</div>
              <p className="mt-1 pre-line text-sm text-muted m-0">
                {defaultBio}
              </p>
            </div>
          ) : null}
        </div>

        {submission.tags.length > 0 ? (
          <div className="tag-list">
            {submission.tags.map((tag) => (
              <Badge key={tag} tone="outline">
                #{tag}
              </Badge>
            ))}
          </div>
        ) : null}

        {submission.notes_to_admin ? (
          <div className="card card-compact bg-sidebar">
            <div className="text-xs font-semibold text-subtle uppercase">
              Internal note from applicant
            </div>
            <p className="mt-1 pre-line m-0">{submission.notes_to_admin}</p>
          </div>
        ) : null}
      </div>
    </Card>

    <Card role="region" aria-labelledby="attached-slides-heading">
      <h2 id="attached-slides-heading" className="section-title">Attached presentation slides</h2>
      {submission.file ? (
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div className="min-w-0 flex items-start gap-3">
            <FileText size={20} className="icon-inline-top" aria-hidden="true" />
            <div className="min-w-0">
              <div className="font-medium wrap-anywhere">{submission.file.original_filename}</div>
              <div className="text-xs text-subtle mt-1 tabular-nums">
                {submission.file.file_kind.toUpperCase()}
                {submission.file.size_bytes != null
                  ? ` · ${formatFileSize(submission.file.size_bytes)}`
                  : ''}
                {submission.file.completed_at
                  ? ` · Completed ${formatEventDateTime(submission.file.completed_at)}`
                  : ''}
                {` · Status: ${submission.file.status}`}
              </div>
              {downloadUrl ? (
                <div className="mt-2 text-xs">
                  <a
                    href={downloadUrl}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="link-underline font-medium"
                  >
                    Open direct download link
                  </a>
                </div>
              ) : null}
            </div>
          </div>

          <Button variant="outline" loading={downloadingSlide} onClick={handleDownloadSlide}>
            <Download size={15} />
            Download slides
          </Button>
        </div>
      ) : (
        <p className="text-muted m-0">The applicant has not uploaded slides for this proposal.</p>
      )}
      {submission.event.status === 'completed' ? (
        <div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-center ui-gap-2 ui-text-sm">
          <strong>Slide sharing</strong>
          <Badge tone={d.speakerOptIn ? 'ink' : 'outline'}>
            {d.speakerOptIn ? 'Speaker agreed to share slides' : 'Speaker has not enabled slide sharing'}
          </Badge>
          <Badge tone={d.adminSlideApproved ? 'ink' : 'outline'}>
            {d.adminSlideApproved ? 'File sharing approved' : 'File sharing not approved'}
          </Badge>
          <span className="text-text-muted">
            {submission.slides_shared_publicly ? 'Available to confirmed attendees' : 'Unavailable to confirmed attendees'}
          </span>
        </div>
      ) : null}
    </Card>
    </>
  );
}
