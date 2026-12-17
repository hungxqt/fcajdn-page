import { profileLinkHref } from '../../lib/profileLinks';
import { Briefcase, ExternalLink, GraduationCap } from 'lucide-react';
import { Badge } from '../ui/shadcn/badge';
import { UserAvatar } from '../ui/UserAvatar';
import { toSafeHttpsHref } from '../../lib/validation';
import type { AvatarView, DirectoryMemberView, TagSuggestionView } from '../../types/api';

const EXPERIENCE_LABELS: Record<string, string> = {
  lt_1: '< 1 yr cloud',
  '1_3': '1–3 yrs cloud',
  '3_5': '3–5 yrs cloud',
  gt_5: '5+ yrs cloud',
};

const ROLE_LABELS: Record<string, string> = {
  speaker: 'Speaker',
  co_speaker: 'Co-speaker',
  attendee: 'Attendee',
};

function roleBadgeVariant(role: string): 'primary' | 'default' | 'outline' {
  if (role === 'speaker' || role === 'co_speaker') return 'primary';
  return 'default';
}

function buildDirectoryAvatar(eventId: string, member: DirectoryMemberView): AvatarView | null {
  if (!member.has_avatar || member.avatar_version <= 0) return null;
  return {
    id: `dir-${eventId}-${member.member_id}-v${member.avatar_version}`,
    url: `/api/v1/events/${encodeURIComponent(eventId)}/directory/${encodeURIComponent(member.member_id)}/avatar?v=${encodeURIComponent(String(member.avatar_version))}`,
    content_type: 'image/webp',
    width: 512,
    height: 512,
    size_bytes: 0,
    updated_at: '',
  };
}

export interface DirectoryMemberCardProps {
  eventId: string;
  member: DirectoryMemberView;
  suggestions?: TagSuggestionView[];
  onTagClick?: (slug: string) => void;
  previewMode?: boolean;
}

export function DirectoryMemberCard({
  eventId,
  member,
  suggestions = [],
  onTagClick,
  previewMode = false,
}: DirectoryMemberCardProps) {
  const suggestionMap = new Map(suggestions.map((s) => [s.slug, s.label]));
  const avatarView = buildDirectoryAvatar(eventId, member);
  const linkedInHref = profileLinkHref('linkedin', member.linkedin_url);
  const gitHubHref = toSafeHttpsHref(member.github_url);
  const expLabel = member.cloud_experience_band
    ? (EXPERIENCE_LABELS[member.cloud_experience_band] ?? null)
    : null;

  const jobLine = [member.job_title?.trim(), member.company_name?.trim()]
    .filter(Boolean)
    .join(' · ');

  return (
    <article className="directory-card" data-slot="directory-member-card">
      <div className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex ui-items-start ui-gap-3">
          <UserAvatar
            avatar={previewMode && !avatarView ? null : avatarView}
            name={member.name}
            size={40}
            decorative
          />
          <div className="min-w-0 flex-1">
            <h3 className="m-0 text-base font-semibold leading-snug text-text-strong">
              {member.name}
            </h3>
            {member.headline ? (
              <p className="m-0 mt-0.5 text-sm text-text-default">{member.headline}</p>
            ) : null}
            <div className="mt-2 flex flex-wrap gap-1.5">
              {member.role_badges.map((badge) => (
                <Badge key={badge} variant={roleBadgeVariant(badge)}>
                  {ROLE_LABELS[badge] ?? badge}
                </Badge>
              ))}
              {expLabel ? <Badge variant="outline">{expLabel}</Badge> : null}
            </div>
          </div>
        </div>

        {jobLine || member.occupation_status ? (
          <p className="m-0 inline-flex flex-wrap items-center gap-1.5 text-xs text-text-muted">
            {member.occupation_status === 'student' ? (
              <GraduationCap className="size-3.5 shrink-0" aria-hidden="true" />
            ) : (
              <Briefcase className="size-3.5 shrink-0" aria-hidden="true" />
            )}
            <span>
              {jobLine || (member.occupation_status === 'student' ? 'Student' : 'Working professional')}
            </span>
          </p>
        ) : null}

        {member.networking_note ? (
          <p className="directory-card-note">{member.networking_note}</p>
        ) : null}

        {member.focus_tags.length > 0 ? (
          <div className="flex flex-wrap gap-1.5" aria-label="Focus topics">
            {member.focus_tags.map((slug) =>
              onTagClick ? (
                <button
                  key={slug}
                  type="button"
                  onClick={() => onTagClick(slug)}
                  className="tag-suggestion-pill"
                >
                  #{suggestionMap.get(slug) ?? slug}
                </button>
              ) : (
                <Badge key={slug} variant="default">
                  #{suggestionMap.get(slug) ?? slug}
                </Badge>
              ),
            )}
          </div>
        ) : null}
      </div>

      {linkedInHref || gitHubHref ? (
        <div className="flex flex-wrap gap-3 border-t border-solid border-border-hairline pt-2.5 text-xs font-medium">
          {linkedInHref ? (
            <a
              href={linkedInHref}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 text-action-primary underline underline-offset-4"
            >
              LinkedIn
              <ExternalLink className="size-3" aria-hidden="true" />
            </a>
          ) : null}
          {gitHubHref ? (
            <a
              href={gitHubHref}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 text-action-primary underline underline-offset-4"
            >
              GitHub
              <ExternalLink className="size-3" aria-hidden="true" />
            </a>
          ) : null}
        </div>
      ) : null}
    </article>
  );
}
