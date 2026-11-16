import { useEffect, useState } from 'react';
import { User } from 'lucide-react';
import {
  acquireAvatarBlobUrl,
  getCachedAvatarBlobUrl,
  markAvatarLoadFailed,
} from '../../lib/avatarCache';
import type { AvatarView } from '../../types/api';

export type UserAvatarSize = 32 | 40 | 96;

export interface UserAvatarProps {
  avatar?: AvatarView | null;
  name: string;
  size?: UserAvatarSize;
  decorative?: boolean;
  userId?: string;
  previewUrl?: string | null;
  className?: string;
}

function extractInitials(name: string): string {
  const parts = name
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (parts.length === 0) return '';
  if (parts.length === 1) {
    const chars = Array.from(parts[0]);
    return chars.slice(0, 2).join('').toUpperCase();
  }
  const first = Array.from(parts[0])[0] ?? '';
  const last = Array.from(parts[parts.length - 1])[0] ?? '';
  return `${first}${last}`.toUpperCase();
}

export function UserAvatar({
  avatar = null,
  name,
  size = 32,
  decorative = false,
  userId,
  previewUrl = null,
  className = '',
}: UserAvatarProps) {
  const avatarId = avatar?.id ?? null;
  const avatarUrl = avatar?.url ?? null;

  const [blobState, setBlobState] = useState<{ avatarId: string; url: string } | null>(() => {
    if (!avatarId) return null;
    const cached = getCachedAvatarBlobUrl(avatarId);
    return cached ? { avatarId, url: cached } : null;
  });
  const [failedPreviewUrl, setFailedPreviewUrl] = useState<string | null>(null);
  const [failedAvatarId, setFailedAvatarId] = useState<string | null>(null);

  useEffect(() => {
    if (previewUrl || !avatarId || !avatarUrl) {
      return;
    }

    const cached = getCachedAvatarBlobUrl(avatarId);
    if (cached) {
      let cancelled = false;
      Promise.resolve().then(() => {
        if (!cancelled) {
          setBlobState({ avatarId, url: cached });
        }
      });
      return () => {
        cancelled = true;
      };
    }

    let active = true;
    const { promise, cancel } = acquireAvatarBlobUrl(
      { id: avatarId, url: avatarUrl },
      { userId },
    );

    promise.then((resolvedUrl) => {
      if (!active) return;
      if (resolvedUrl) {
        setBlobState({ avatarId, url: resolvedUrl });
      } else {
        setBlobState(null);
      }
    });

    return () => {
      active = false;
      cancel();
    };
  }, [avatarId, avatarUrl, previewUrl, userId]);

  const activeBlobUrl =
    avatarId && blobState?.avatarId === avatarId && failedAvatarId !== avatarId
      ? blobState.url
      : null;

  const activePreviewUrl =
    previewUrl && failedPreviewUrl !== previewUrl ? previewUrl : null;

  const resolvedSrc = activePreviewUrl ?? activeBlobUrl;
  const initials = extractInitials(name);
  const iconSize = size >= 96 ? 34 : size >= 40 ? 18 : 15;
  const sizeClass = `user-avatar user-avatar-${size} ${className}`.trim();

  if (resolvedSrc) {
    return (
      <span className={sizeClass} aria-hidden={decorative || undefined}>
        <img
          src={resolvedSrc}
          alt={decorative ? '' : name}
          className="user-avatar-img"
          onError={() => {
            if (activePreviewUrl) {
              setFailedPreviewUrl(activePreviewUrl);
            } else if (avatarId) {
              setFailedAvatarId(avatarId);
              markAvatarLoadFailed(avatarId);
              setBlobState(null);
            }
          }}
        />
      </span>
    );
  }

  return (
    <span
      className={`${sizeClass} user-avatar-fallback`}
      role={decorative ? undefined : 'img'}
      aria-label={decorative ? undefined : name}
      aria-hidden={decorative || undefined}
    >
      {initials ? (
        <span aria-hidden="true" className="user-avatar-initials">
          {initials}
        </span>
      ) : (
        <User size={iconSize} strokeWidth={1.75} aria-hidden="true" />
      )}
    </span>
  );
}
