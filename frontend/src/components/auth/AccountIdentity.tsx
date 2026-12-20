import { Badge } from '../ui/Card';
import { UserAvatar } from '../ui/UserAvatar';
import { memberStateLabel } from '../../lib/accountsApi';
import type { AccountMemberView, AvatarView } from '../../types/api';

/**
 * One account of this browser's list: avatar, name, email and badges (active, role, state).
 * Only the active account may pass its `avatar`; others show initials, so the page makes no
 * avatar request for them (ADR-multi-account 3.9.5, MA-T4-08).
 */
export function AccountIdentity({
  member,
  avatar = null,
}: {
  member: AccountMemberView;
  avatar?: AvatarView | null;
}) {
  const state = memberStateLabel(member);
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
      </span>
      <span className="ui-flex shrink-0 ui-flex-wrap ui-justify-end ui-gap-1">
        {member.active ? <Badge tone="ink">Active</Badge> : null}
        {member.user.role === 'admin' ? (
          <Badge tone="outline">Admin</Badge>
        ) : member.privileged ? (
          <Badge tone="outline">Event staff</Badge>
        ) : null}
        {state ? <Badge tone="neutral">{state}</Badge> : null}
      </span>
    </span>
  );
}
