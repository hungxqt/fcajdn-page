import { useState } from 'react';
import { cn } from '@/lib/utils';
import { getSponsorInitials } from '@/lib/sponsors';

export type SponsorLogoSize = 'sm' | 'md' | 'lg';

const CONTAINER_SIZE_CLASSES: Record<SponsorLogoSize, string> = {
  sm: 'h-[48px] w-[112px] px-2 py-1.5',
  md: 'h-[64px] w-[160px] px-3 py-2',
  lg: 'h-[76px] w-[184px] px-3.5 py-2.5',
};

const IMAGE_SIZE_CLASSES: Record<SponsorLogoSize, string> = {
  sm: 'max-h-[36px] max-w-[96px]',
  md: 'max-h-[48px] max-w-[136px]',
  lg: 'max-h-[56px] max-w-[160px]',
};

export interface SponsorLogoImageProps {
  name: string;
  logoUrl: string | null;
  logoWidth?: number | null;
  logoHeight?: number | null;
  size?: SponsorLogoSize;
  /** Set true when adjacent visible text inside the same interactive link already names the sponsor. */
  decorative?: boolean;
  className?: string;
}

/**
 * Monochrome fixed-light container for transparent alpha-preserving sponsor logos.
 * Falls back cleanly to high-contrast sponsor initials when no logo exists or fails to load.
 */
export function SponsorLogoImage({
  name,
  logoUrl,
  logoWidth,
  logoHeight,
  size = 'md',
  decorative = false,
  className,
}: SponsorLogoImageProps) {
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const showImage = Boolean(logoUrl && failedUrl !== logoUrl);

  return (
    <div
      data-slot="sponsor-logo-frame"
      className={cn(
        'ui-inline-flex shrink-0 ui-items-center ui-justify-center rounded-sm border border-solid border-border-hairline bg-surface-base text-text-strong',
        CONTAINER_SIZE_CLASSES[size],
        className,
      )}
    >
      {showImage && logoUrl ? (
        <img
          src={logoUrl}
          alt={decorative ? '' : `${name} logo`}
          aria-hidden={decorative ? 'true' : undefined}
          width={logoWidth ?? undefined}
          height={logoHeight ?? undefined}
          loading="lazy"
          decoding="async"
          onError={() => setFailedUrl(logoUrl)}
          className={cn(
            'block h-auto w-auto object-contain select-none',
            IMAGE_SIZE_CLASSES[size],
          )}
        />
      ) : (
        <span
          aria-hidden={decorative ? 'true' : undefined}
          aria-label={decorative ? undefined : `${name} emblem`}
          className="font-mono ui-text-sm font-semibold tracking-wider text-text-strong uppercase"
        >
          {getSponsorInitials(name)}
        </span>
      )}
    </div>
  );
}
