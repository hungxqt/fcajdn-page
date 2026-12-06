import { useState } from 'react';
import { toSafeMemberAvatarUrl } from '../../lib/membersApi';

export type MemberAvatarSize = 'sm' | 'md' | 'lg';

function computeInitials(name: string): string {
  const parts = name
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (parts.length === 0) return 'M';
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0] ?? ''}${parts[parts.length - 1][0] ?? ''}`.toUpperCase();
}

export interface MemberAvatarProps {
  name: string;
  avatarUrl?: string | null;
  size?: MemberAvatarSize;
}

export function MemberAvatar({ name, avatarUrl, size = 'md' }: MemberAvatarProps) {
  const safeSrc = toSafeMemberAvatarUrl(avatarUrl);
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const showImage = Boolean(safeSrc) && failedSrc !== safeSrc;
  const initials = computeInitials(name);

  return (
    <span className={`member-avatar member-avatar--${size}`} aria-hidden="true">
      {showImage && safeSrc ? (
        <img
          src={safeSrc}
          alt=""
          className="member-avatar-img"
          loading="lazy"
          decoding="async"
          onError={() => setFailedSrc(safeSrc)}
        />
      ) : (
        <span>{initials}</span>
      )}
    </span>
  );
}
