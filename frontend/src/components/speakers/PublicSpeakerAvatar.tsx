import { useState } from 'react';
import { isSafeSameOriginApiUrl } from '../../lib/avatarCache';
import { cn } from '@/lib/utils';

export type PublicSpeakerAvatarSize = 'sm' | 'md' | 'lg';

const SIZE_PX: Record<PublicSpeakerAvatarSize, number> = {
  sm: 32,
  md: 44,
  lg: 80,
};

const SIZE_CLASSES: Record<PublicSpeakerAvatarSize, string> = {
  sm: 'size-8 text-xs',
  md: 'size-11 text-sm',
  lg: 'size-20 text-2xl',
};

function getInitials(name: string): string {
  const parts = name
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (parts.length === 0) return 'S';
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return `${parts[0][0] ?? ''}${parts[parts.length - 1][0] ?? ''}`.toUpperCase();
}

function toSafePublicAvatarSrc(avatarUrl: string | null | undefined): string | null {
  if (!avatarUrl) return null;
  if (!isSafeSameOriginApiUrl(avatarUrl)) return null;
  return avatarUrl.startsWith('/api/v1/speakers/') ? avatarUrl : null;
}

export interface PublicSpeakerAvatarProps {
  name: string;
  avatarUrl?: string | null;
  size?: PublicSpeakerAvatarSize;
  alt?: string;
}

export function PublicSpeakerAvatar({
  name,
  avatarUrl,
  size = 'md',
  alt = '',
}: PublicSpeakerAvatarProps) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const safeSrc = toSafePublicAvatarSrc(avatarUrl);
  const showImage = Boolean(safeSrc) && failedSrc !== safeSrc;
  const px = SIZE_PX[size];

  return (
    <span
      className={cn(
        'inline-flex shrink-0 items-center justify-center overflow-hidden rounded-full border border-solid border-border-hairline bg-surface-muted font-semibold text-text-default select-none',
        SIZE_CLASSES[size],
      )}
      aria-hidden={alt === '' ? 'true' : undefined}
    >
      {showImage && safeSrc ? (
        <img
          src={safeSrc}
          alt={alt}
          width={px}
          height={px}
          loading="lazy"
          decoding="async"
          className="block size-full object-cover"
          onError={() => setFailedSrc(safeSrc)}
        />
      ) : (
        <span className="leading-none">{getInitials(name)}</span>
      )}
    </span>
  );
}
