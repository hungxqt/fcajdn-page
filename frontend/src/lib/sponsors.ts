import { ApiError } from './apiError';
import { getFriendlyErrorMessage } from './errors';
import type {
  CommunityPartnerTier,
  EventSponsorPublicView,
  EventSponsorTier,
} from '../types/api';

export const SPONSOR_LOGO_MAX_BYTES = 2 * 1024 * 1024; // 2 MiB
export const SPONSOR_LOGO_ACCEPT =
  '.png,.jpg,.jpeg,.webp,image/png,image/jpeg,image/webp';

const ALLOWED_SPONSOR_LOGO_EXTENSIONS = ['.png', '.jpg', '.jpeg', '.webp'];
const ALLOWED_SPONSOR_LOGO_MIME_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
]);

export interface TierMeta {
  label: string;
  groupTitle: string;
  badgeTone: 'ink' | 'outline' | 'neutral';
}

export const EVENT_SPONSOR_TIERS: readonly EventSponsorTier[] = [
  'platinum',
  'gold',
  'silver',
  'venue',
  'community',
  'swag',
  'media',
];

export const EVENT_SPONSOR_TIER_META: Record<EventSponsorTier, TierMeta> = {
  platinum: { label: 'Platinum Sponsor', groupTitle: 'Platinum Sponsors', badgeTone: 'ink' },
  gold: { label: 'Gold Sponsor', groupTitle: 'Gold Sponsors', badgeTone: 'ink' },
  silver: { label: 'Silver Sponsor', groupTitle: 'Silver Sponsors', badgeTone: 'outline' },
  venue: { label: 'Venue Partner', groupTitle: 'Venue Partners', badgeTone: 'outline' },
  community: { label: 'Community Partner', groupTitle: 'Community Partners', badgeTone: 'neutral' },
  swag: { label: 'Swag Partner', groupTitle: 'Swag Partners', badgeTone: 'neutral' },
  media: { label: 'Media Partner', groupTitle: 'Media Partners', badgeTone: 'neutral' },
};

export const COMMUNITY_PARTNER_TIERS: readonly CommunityPartnerTier[] = [
  'principal',
  'community',
  'venue',
  'media',
  'ecosystem',
];

export const COMMUNITY_PARTNER_TIER_META: Record<
  CommunityPartnerTier,
  { label: string; badgeTone: 'ink' | 'outline' | 'neutral' }
> = {
  principal: { label: 'Principal Partner', badgeTone: 'ink' },
  community: { label: 'Community Partner', badgeTone: 'outline' },
  venue: { label: 'Venue Partner', badgeTone: 'outline' },
  media: { label: 'Media Partner', badgeTone: 'neutral' },
  ecosystem: { label: 'Ecosystem Partner', badgeTone: 'neutral' },
};

export function validateSponsorLogoFile(file: File): string | null {
  if (file.size <= 0) {
    return 'Select a non-empty image file.';
  }
  const lowerName = file.name.toLowerCase();
  const mime = file.type.toLowerCase();
  if (mime === 'image/svg+xml' || lowerName.endsWith('.svg')) {
    return 'SVG images are not supported for sponsor logos. Upload a PNG, JPEG, or WebP image.';
  }
  if (file.size > SPONSOR_LOGO_MAX_BYTES) {
    return 'The sponsor logo exceeds the 2 MiB size limit.';
  }
  if (mime && !ALLOWED_SPONSOR_LOGO_MIME_TYPES.has(mime)) {
    return 'Select a PNG, JPEG, or WebP image.';
  }
  const hasAllowedExt = ALLOWED_SPONSOR_LOGO_EXTENSIONS.some((ext) => lowerName.endsWith(ext));
  if (!mime && !hasAllowedExt) {
    return 'Select a PNG, JPEG, or WebP image.';
  }
  return null;
}

export function getSponsorInitials(name: string): string {
  const words = name
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (words.length === 0) return 'SP';
  if (words.length === 1) {
    return Array.from(words[0]).slice(0, 2).join('').toUpperCase();
  }
  const first = Array.from(words[0])[0] ?? '';
  const second = Array.from(words[1])[0] ?? '';
  return `${first}${second}`.toUpperCase();
}

export interface EventSponsorTierGroup {
  tier: EventSponsorTier;
  meta: TierMeta;
  items: EventSponsorPublicView[];
}

export function groupEventSponsorsByTier(
  items: readonly EventSponsorPublicView[],
): EventSponsorTierGroup[] {
  const byTier = new Map<EventSponsorTier, EventSponsorPublicView[]>();
  for (const item of items) {
    const bucket = byTier.get(item.tier) ?? [];
    bucket.push(item);
    byTier.set(item.tier, bucket);
  }
  return EVENT_SPONSOR_TIERS.flatMap((tier) => {
    const groupItems = byTier.get(tier);
    if (!groupItems || groupItems.length === 0) return [];
    const sorted = [...groupItems].sort(
      (a, b) =>
        a.display_order - b.display_order ||
        a.sponsor.name.localeCompare(b.sponsor.name),
    );
    return [{ tier, meta: EVENT_SPONSOR_TIER_META[tier], items: sorted }];
  });
}

export function getSponsorFriendlyErrorMessage(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.code === 'concurrent_upload_in_progress') {
      return 'A sponsor logo upload is already in progress. Wait a moment and try again.';
    }
    if (err.code === 'precondition_failed' || err.code === 'precondition_required') {
      return 'The sponsor logo changed elsewhere. Refresh the sponsor details and try again.';
    }
  }
  return getFriendlyErrorMessage(err);
}
