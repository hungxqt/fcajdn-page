import { profileLinkHref } from '../../lib/profileLinks';
import { useEffect, useState, type ReactNode, type Ref } from 'react';
import { Link } from 'react-router-dom';
import { Briefcase, Calendar, Check, Copy, ExternalLink, Mic, Settings } from 'lucide-react';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import { toSafeHttpsHref } from '../../lib/validation';
import type { MemberProfileView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { MemberAvatar, type MemberAvatarSize } from './MemberAvatar';

function formatMemberSince(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '—';
  return new Intl.DateTimeFormat('en-US', {
    month: 'long',
    year: 'numeric',
    timeZone: 'Asia/Ho_Chi_Minh',
  }).format(date);
}

function formatOccupation(raw: string | null): string | null {
  switch (raw) {
    case 'student':
      return 'Student';
    case 'working':
      return 'Working professional';
    case 'other':
      return 'Community member';
    default:
      return raw ? raw : null;
  }
}

export interface MemberProfileHeaderProps {
  profile: MemberProfileView;
  /** Hides the About, tag and summary blocks (contribution page). */
  compact?: boolean;
  avatarSize?: MemberAvatarSize;
  /** All-time rank 1-3 adds the honor ring to the avatar. */
  honorRank?: number | null;
  /** Rendered under the name. */
  meta?: ReactNode;
  /** Rendered in the actions column. */
  aside?: ReactNode;
  /** Forwarded to the name `<h1>`, which then also gets `tabIndex={-1}` and `data-page-heading`. */
  headingRef?: Ref<HTMLHeadingElement>;
}

export function MemberProfileHeader({
  profile,
  compact = false,
  avatarSize = 'lg',
  honorRank,
  meta,
  aside,
  headingRef,
}: MemberProfileHeaderProps) {
  const [copied, setCopied] = useState(false);
  const [copyError, setCopyError] = useState<string | null>(null);

  useEffect(() => {
    if (!copied) return undefined;
    const timer = window.setTimeout(() => setCopied(false), 2500);
    return () => window.clearTimeout(timer);
  }, [copied]);

  async function handleCopyLink() {
    setCopyError(null);
    const shareUrl =
      typeof window !== 'undefined'
        ? `${window.location.origin}/members/${encodeURIComponent(profile.id)}`
        : `/members/${encodeURIComponent(profile.id)}`;
    if (!navigator?.clipboard?.writeText) {
      setCopyError('Copy is unavailable in this browser.');
      return;
    }
    try {
      await navigator.clipboard.writeText(shareUrl);
      setCopied(true);
    } catch {
      setCopyError('Could not copy profile link.');
    }
  }

  const externalLinks = profile.links
    ? [
        { key: 'github', label: 'GitHub', href: toSafeHttpsHref(profile.links.github_url) },
        { key: 'linkedin', label: 'LinkedIn', href: profileLinkHref('linkedin', profile.links.linkedin_url) },
        { key: 'website', label: 'Website', href: toSafeHttpsHref(profile.links.website_url) },
      ].filter((item): item is { key: string; label: string; href: string } => Boolean(item.href))
    : [];

  const summaryItems = [
    { key: 'events', label: 'Events attended', count: profile.summary.events_attended_count },
    { key: 'talks', label: 'Talks given', count: profile.summary.talks_given_count },
    { key: 'volunteers', label: 'Volunteer shifts', count: profile.summary.volunteers_completed_count },
    { key: 'certs', label: 'Certificates', count: profile.summary.certificates_count },
    { key: 'badges', label: 'Badges', count: profile.summary.badges_earned_count },
  ].filter((item): item is { key: string; label: string; count: number } => item.count !== null);

  const profRoleParts = profile.professional_info
    ? [
        profile.professional_info.job_title,
        profile.professional_info.company_name,
        !profile.professional_info.job_title && !profile.professional_info.company_name
          ? formatOccupation(profile.professional_info.occupation_status)
          : null,
      ].filter(Boolean)
    : [];

  return (
    <div className="flex flex-col gap-4">
      {profile.is_owner_preview ? (
        <Alert
          tone="info"
          title="Owner preview mode"
          action={
            <Button asChild variant="secondary" size="sm">
              <Link to={`${ACCOUNT_PATHS.profile}#member-profile`}>Configure visibility</Link>
            </Button>
          }
        >
          Your public community profile is currently private. Only you can view this preview until
          you opt in from Account settings.
        </Alert>
      ) : null}

      <Card data-slot="member-profile-header">
        <div className="flex flex-wrap items-start justify-between gap-5">
          <div className="flex min-w-0 flex-1 flex-wrap items-start gap-5">
            <MemberAvatar
              name={profile.name}
              avatarUrl={profile.avatar_url}
              size={avatarSize}
              honorRank={honorRank}
            />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone="neutral">Community Member</Badge>
                {profile.is_owner ? (
                  <Badge tone={profile.public_profile_enabled ? 'ink' : 'outline'}>
                    {profile.public_profile_enabled ? 'Public profile active' : 'Private preview'}
                  </Badge>
                ) : null}
              </div>
              {headingRef ? (
                <h1
                  ref={headingRef}
                  tabIndex={-1}
                  data-page-heading=""
                  className="page-title mt-2 mb-1"
                >
                  {profile.name}
                </h1>
              ) : (
                <h1 className="page-title mt-2 mb-1">{profile.name}</h1>
              )}
              {meta ? <div className="mt-1">{meta}</div> : null}
              {profile.headline ? (
                <p className="m-0 text-sm font-medium text-text-default">{profile.headline}</p>
              ) : null}
              <p className="mt-1 mb-0 flex items-center gap-1.5 text-xs text-text-subtle">
                <Calendar size={13} aria-hidden="true" />
                <span>Member since {formatMemberSince(profile.member_since)}</span>
              </p>

              {profile.professional_info ? (
                <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-text-muted">
                  {profRoleParts.length > 0 ? (
                    <span className="inline-flex items-center gap-1.5">
                      <Briefcase size={13} aria-hidden="true" />
                      <span>{profRoleParts.join(' · ')}</span>
                    </span>
                  ) : null}
                  {profile.professional_info.cloud_experience_band ? (
                    <span>Cloud experience: {profile.professional_info.cloud_experience_band}</span>
                  ) : null}
                </div>
              ) : null}

              {externalLinks.length > 0 ? (
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  {externalLinks.map((link) => (
                    <a
                      key={link.key}
                      href={link.href}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-1.5 rounded-full border border-solid border-border-hairline bg-surface-base px-2.5 py-1 text-xs font-medium text-text-strong no-underline hover:border-border-default hover:underline"
                    >
                      <span>{link.label}</span>
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ))}
                </div>
              ) : null}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {aside}
            {profile.public_profile_enabled ? (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => {
                  void handleCopyLink();
                }}
              >
                {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
                <span>{copied ? 'Copied link' : 'Copy profile link'}</span>
              </Button>
            ) : null}
            {profile.speaker_portfolio_url ? (
              <Button asChild variant="secondary" size="sm">
                <Link to={profile.speaker_portfolio_url}>
                  <Mic size={14} aria-hidden="true" />
                  <span>Speaker Portfolio</span>
                </Link>
              </Button>
            ) : null}
            {profile.is_owner ? (
              <Button asChild variant="outline" size="sm">
                <Link to={`${ACCOUNT_PATHS.profile}#member-profile`}>
                  <Settings size={14} aria-hidden="true" />
                  <span>Edit profile</span>
                </Link>
              </Button>
            ) : null}
          </div>
        </div>

        <span className="sr-only" role="status" aria-live="polite">
          {copied ? 'Profile link copied to clipboard.' : copyError ?? ''}
        </span>
        {copyError ? (
          <p className="mt-2 mb-0 text-xs text-status-error-text">{copyError}</p>
        ) : null}

        {!compact && profile.member_bio ? (
          <div className="mt-5 border-t border-border-hairline pt-4">
            <h2 className="section-title mb-2">About</h2>
            <p className="m-0 whitespace-pre-wrap text-sm text-text-muted">{profile.member_bio}</p>
          </div>
        ) : null}

        {!compact &&
        ((profile.interest_tags && profile.interest_tags.length > 0) ||
          (profile.expertise_tags && profile.expertise_tags.length > 0)) ? (
          <div className="mt-4 flex flex-col gap-3 border-t border-border-hairline pt-4">
            {profile.interest_tags && profile.interest_tags.length > 0 ? (
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-medium text-text-muted">Interests:</span>
                {profile.interest_tags.map((tag) => (
                  <Badge key={tag} tone="neutral">
                    {tag}
                  </Badge>
                ))}
              </div>
            ) : null}
            {profile.expertise_tags && profile.expertise_tags.length > 0 ? (
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-medium text-text-muted">Expertise:</span>
                {profile.expertise_tags.map((tag) => (
                  <Badge key={tag} tone="ink">
                    {tag}
                  </Badge>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}

        {!compact && summaryItems.length > 0 ? (
          <dl className="mt-5 grid grid-cols-2 gap-3 border-t border-border-hairline pt-4 sm:grid-cols-3 md:grid-cols-5">
            {summaryItems.map((item) => (
              <div key={item.key} className="rounded-lg bg-surface-muted px-3 py-2.5">
                <dt className="text-xs text-text-muted">{item.label}</dt>
                <dd className="m-0 mt-0.5 font-mono text-lg font-semibold text-text-strong">
                  {item.count}
                </dd>
              </div>
            ))}
          </dl>
        ) : null}
      </Card>
    </div>
  );
}
