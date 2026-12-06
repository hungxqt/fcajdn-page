import { Link } from 'react-router-dom';
import { Badge } from '../ui/Card';
import { MemberAvatar } from './MemberAvatar';

export interface MemberIdentityChipProps {
  memberId: string;
  name: string;
  avatarUrl?: string | null;
  subtitle?: string | null;
  badgeLabel?: string | null;
  linkToProfile?: boolean;
}

export function MemberIdentityChip({
  memberId,
  name,
  avatarUrl,
  subtitle,
  badgeLabel,
  linkToProfile = true,
}: MemberIdentityChipProps) {
  const content = (
    <span className="inline-flex min-w-0 items-center gap-2.5">
      <MemberAvatar name={name} avatarUrl={avatarUrl} size="sm" />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium text-text-strong">{name}</span>
        {subtitle ? (
          <span className="block truncate text-xs text-text-muted">{subtitle}</span>
        ) : null}
      </span>
      {badgeLabel ? <Badge tone="neutral">{badgeLabel}</Badge> : null}
    </span>
  );

  if (!linkToProfile) {
    return (
      <div className="inline-flex min-w-0 items-center gap-2" data-slot="member-identity-chip">
        {content}
      </div>
    );
  }

  return (
    <Link
      to={`/members/${encodeURIComponent(memberId)}`}
      className="inline-flex min-w-0 items-center gap-2 rounded-lg p-1 text-text-strong no-underline transition-colors hover:bg-surface-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
      data-slot="member-identity-chip"
    >
      {content}
    </Link>
  );
}
