import { Badge } from '../ui/Card';
import { UserAvatar } from '../ui/UserAvatar';
import { memberStateLabel } from '../../lib/accountsApi';
import type { AccountMemberView, AvatarView } from '../../types/api';

/**
 * One account of this browser's list: avatar, name, email and badges (active, role, state).
 * The badges sit under the email, so a narrow screen keeps the name readable. Only the active
 * account may pass its `avatar`; others show initials, so the page makes no avatar request for
 * them (ADR-multi-account 3.9.5, MA-T4-08).
 */
export function AccountIdentity({
  member,
  avatar = null,
}: {
  member: AccountMemberView;
  avatar?: AvatarView | null;
}) {
  const state = memberStateLabel(member);
  const role = member.user.role === 'admin' ? 'Admin' : member.privileged ? 'Event staff' : null;
  const hasBadges = member.active || role !== null || state !== null;
  return (
    <span className="ui-flex min-w-0 flex-1 ui-items-center ui-gap-3">
      <UserAvatar
        avatar={member.active ? avatar : null}
        name={member.user.name}
        userId={member.active ? member.user.id : undefined}
        size={40}
        decorative
      />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium text-text-strong">{member.user.name}</span>
        <span className="block truncate text-xs text-text-muted">{member.user.email}</span>
        {hasBadges ? (
          <span className="mt-1 ui-flex ui-flex-wrap ui-gap-1">
            {member.active ? <Badge tone="ink">Active</Badge> : null}
            {role ? <Badge tone="outline">{role}</Badge> : null}
            {state ? <Badge tone="neutral">{state}</Badge> : null}
          </span>
        ) : null}
      </span>
    </span>
  );
}
