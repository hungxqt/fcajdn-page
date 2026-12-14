import { displayDayInVietnamTime, formatDateRange } from './format';
import { wrapTicketTitle } from './ticketImage';

export type ShareCardType =
  | 'attendance_certificate'
  | 'speaker_certificate'
  | 'event_recap'
  | 'community_milestone'
  | 'earned_badge';

export type ShareCardFormat = 'landscape' | 'square';

export const SHARE_CARD_DIMENSIONS: Record<ShareCardFormat, { width: number; height: number }> = {
  landscape: { width: 1200, height: 630 },
  square: { width: 1080, height: 1080 },
};

export interface ShareCardVisibilityOptions {
  showRecipientName: boolean;
  showDate: boolean;
  showVerificationQr: boolean;
  showVerificationCode: boolean;
  showTopicTitle: boolean;
  showCheckInStatus: boolean;
  showActivityStats: boolean;
  showDescription: boolean;
  showAwardedDate: boolean;
}

export interface ShareCardOptions {
  format: ShareCardFormat;
  visibility: ShareCardVisibilityOptions;
}

export interface AttendanceCertificateCardPayload {
  type: 'attendance_certificate';
  certificateCode: string;
  recipientName: string;
  eventId: string;
  eventTitle: string;
  eventStartsAt: string;
  eventEndsAt: string;
  verifyUrl: string;
}

export interface SpeakerCertificateCardPayload {
  type: 'speaker_certificate';
  certificateCode: string;
  recipientName: string;
  eventId: string;
  eventTitle: string;
  topicTitle?: string | null;
  eventStartsAt: string;
  eventEndsAt: string;
  verifyUrl: string;
}

export interface EventRecapCardPayload {
  type: 'event_recap';
  eventId: string;
  eventTitle: string;
  eventStartsAt?: string | null;
  eventEndsAt?: string | null;
  recipientName?: string | null;
  roleSummary: string;
  checkedIn: boolean;
  questionsAskedCount: number;
  talks: Array<{ topicTitle: string; role: string }>;
  badgesEarnedCount: number;
  eventUrl: string;
  certificateVerifyUrl?: string | null;
  certificateCode?: string | null;
}

export interface CommunityMilestoneCardPayload {
  type: 'community_milestone';
  milestoneSlug: string;
  milestoneLabel: string;
  metricValue: string;
  recipientName?: string | null;
  achievedAt?: string | null;
  subtitle?: string | null;
  profileUrl: string;
}

export interface EarnedBadgeCardPayload {
  type: 'earned_badge';
  badgeSlug: string;
  badgeName: string;
  badgeDescription: string;
  iconKey: string;
  recipientName?: string | null;
  awardedAt?: string | null;
  profileUrl: string;
}

export type ShareCardPayload =
  | AttendanceCertificateCardPayload
  | SpeakerCertificateCardPayload
  | EventRecapCardPayload
  | CommunityMilestoneCardPayload
  | EarnedBadgeCardPayload;

export interface ShareCardRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ShareCardStatItem {
  label: string;
  value: string;
}

export interface ShareCardLayout {
  format: ShareCardFormat;
  width: number;
  height: number;
  paddingX: number;
  paddingTop: number;
  paddingBottom: number;
  accentLabel: string;
  headlineFont: string;
  headlineFontSize: number;
  headlineLineHeight: number;
  headlineLines: string[];
  headlineStartY: number;
  headlineBottomY: number;
  recipientLine: string | null;
  recipientY: number | null;
  dateLine: string | null;
  dateY: number | null;
  topicLines: string[];
  topicStartY: number | null;
  stats: ShareCardStatItem[];
  statsY: number | null;
  statsBoxHeight: number;
  descriptionLines: string[];
  descriptionStartY: number | null;
  hasQr: boolean;
  qrBox: ShareCardRect | null;
  qrSize: number;
  codeText: string | null;
  codeY: number | null;
  footerBaseline: number;
  footerLeftText: string;
  footerRightText: string;
}

export interface ShareCardCapabilities {
  hasRecipient: boolean;
  hasDate: boolean;
  hasVerificationQr: boolean;
  hasVerificationCode: boolean;
  hasTopicTitle: boolean;
  hasCheckInStatus: boolean;
  hasActivityStats: boolean;
  hasDescription: boolean;
  hasAwardedDate: boolean;
}

interface ShareCardThemeTokens {
  surfaceBase: string;
  surfaceMuted: string;
  borderHairline: string;
  borderDefault: string;
  textStrong: string;
  textDefault: string;
  textMuted: string;
  textSubtle: string;
  textInverse: string;
  actionPrimary: string;
  accentBg: string;
  accentText: string;
  accentBorder: string;
  stripeColor: string;
}

const DEFAULT_FALLBACK_ORIGIN = 'https://fcaj-danang.example';
const MAX_HEADLINE_LINES = 3;
const MAX_TOPIC_LINES = 2;
const MAX_DESCRIPTION_LINES = 3;

export function defaultShareCardVisibility(type: ShareCardType): ShareCardVisibilityOptions {
  return {
    showRecipientName: true,
    showDate: true,
    showVerificationQr:
      type === 'attendance_certificate' || type === 'speaker_certificate' || type === 'event_recap',
    showVerificationCode: type === 'attendance_certificate' || type === 'speaker_certificate',
    showTopicTitle: type === 'speaker_certificate',
    showCheckInStatus: type === 'event_recap',
    showActivityStats: type === 'event_recap',
    showDescription: type === 'earned_badge' || type === 'community_milestone',
    showAwardedDate: type === 'earned_badge' || type === 'community_milestone',
  };
}

export function defaultShareCardOptions(
  type: ShareCardType,
  format: ShareCardFormat = 'landscape',
): ShareCardOptions {
  return {
    format,
    visibility: defaultShareCardVisibility(type),
  };
}

export function getShareCardCapabilities(payload: ShareCardPayload): ShareCardCapabilities {
  const hasQrUrl = Boolean(getQrTargetUrl(payload));
  const hasCertCode =
    payload.type === 'attendance_certificate' ||
    payload.type === 'speaker_certificate' ||
    (payload.type === 'event_recap' && Boolean(payload.certificateCode));
  return {
    hasRecipient: Boolean(getRecipientName(payload)),
    hasDate:
      payload.type === 'attendance_certificate' ||
      payload.type === 'speaker_certificate' ||
      (payload.type === 'event_recap' && Boolean(payload.eventStartsAt)),
    hasVerificationQr: hasQrUrl,
    hasVerificationCode: hasCertCode,
    hasTopicTitle: payload.type === 'speaker_certificate' && Boolean(payload.topicTitle?.trim()),
    hasCheckInStatus: payload.type === 'event_recap',
    hasActivityStats: payload.type === 'event_recap',
    hasDescription:
      (payload.type === 'earned_badge' && Boolean(payload.badgeDescription.trim())) ||
      (payload.type === 'community_milestone' && Boolean(payload.subtitle?.trim())),
    hasAwardedDate:
      (payload.type === 'earned_badge' && Boolean(payload.awardedAt)) ||
      (payload.type === 'community_milestone' && Boolean(payload.achievedAt)),
  };
}

/**
 * Wraps text with `wrapTicketTitle`, breaks overlong single tokens on grapheme boundaries,
 * and clamps to `maxLines` with a Unicode ellipsis (`…`) when truncated.
 */
export function wrapShareCardText(
  text: string,
  maxWidth: number,
  measure: (value: string) => number,
  maxLines = MAX_HEADLINE_LINES,
): string[] {
  const normalized = text.replace(/\s+/g, ' ').trim();
  if (!normalized) return [''];

  const safeLimit = Math.max(1, Math.floor(maxLines));
  const safeWidth = Math.max(40, maxWidth);
  const rawWrapped = wrapTicketTitle(normalized, safeWidth, measure);

  // Split any individual token wider than safeWidth so long unbroken strings stay in-bounds.
  const lines: string[] = [];
  for (const segment of rawWrapped) {
    if (measure(segment) <= safeWidth) {
      lines.push(segment);
      continue;
    }
    let current = '';
    for (const ch of Array.from(segment)) {
      const next = current + ch;
      if (current && measure(next) > safeWidth) {
        lines.push(current);
        current = ch;
      } else {
        current = next;
      }
    }
    if (current) lines.push(current);
  }

  if (lines.length <= safeLimit) {
    return lines;
  }

  const clipped = lines.slice(0, safeLimit);
  let lastLine = clipped[safeLimit - 1];
  const ellipsis = '…';
  while (lastLine.length > 0 && measure(`${lastLine}${ellipsis}`) > safeWidth) {
    const chars = Array.from(lastLine);
    chars.pop();
    lastLine = chars.join('').trimEnd();
  }
  clipped[safeLimit - 1] = lastLine ? `${lastLine}${ellipsis}` : ellipsis;
  return clipped;
}

export function sanitizeShareCardSlug(raw: string): string {
  const ascii = raw
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  let trimmed = ascii;
  if (ascii.length > 48) {
    const window = ascii.slice(0, 48);
    const lastDash = window.lastIndexOf('-');
    trimmed = lastDash >= 16 ? window.slice(0, lastDash) : window;
  }
  trimmed = trimmed.replace(/-+$/g, '');
  return trimmed || 'card';
}

export function buildShareCardFilename(payload: ShareCardPayload, format: ShareCardFormat): string {
  const typePrefix: Record<ShareCardType, string> = {
    attendance_certificate: 'attendance-cert',
    speaker_certificate: 'speaker-cert',
    event_recap: 'event-recap',
    community_milestone: 'milestone',
    earned_badge: 'badge',
  };
  let slugSource = '';
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
    case 'event_recap':
      slugSource = payload.eventTitle;
      break;
    case 'community_milestone':
      slugSource = payload.milestoneSlug || payload.milestoneLabel;
      break;
    case 'earned_badge':
      slugSource = payload.badgeSlug || payload.badgeName;
      break;
  }
  const suffix = format === 'square' ? '-square' : '';
  return `fcaj-${typePrefix[payload.type]}-${sanitizeShareCardSlug(slugSource)}${suffix}.png`;
}

function resolveAbsoluteUrl(pathOrUrl: string): string {
  const trimmed = pathOrUrl.trim();
  if (!trimmed) {
    return typeof window !== 'undefined' && window.location?.origin
      ? window.location.origin
      : DEFAULT_FALLBACK_ORIGIN;
  }
  if (/^https?:\/\//i.test(trimmed)) {
    return trimmed;
  }
  const origin =
    typeof window !== 'undefined' && window.location?.origin
      ? window.location.origin
      : DEFAULT_FALLBACK_ORIGIN;
  return trimmed.startsWith('/') ? `${origin}${trimmed}` : `${origin}/${trimmed}`;
}

export function getShareTargetUrl(payload: ShareCardPayload): string {
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
      return resolveAbsoluteUrl(payload.verifyUrl);
    case 'event_recap':
      return resolveAbsoluteUrl(payload.certificateVerifyUrl || payload.eventUrl);
    case 'community_milestone':
    case 'earned_badge':
      return resolveAbsoluteUrl(payload.profileUrl);
  }
}

export function getQrTargetUrl(payload: ShareCardPayload): string | null {
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
      return resolveAbsoluteUrl(payload.verifyUrl);
    case 'event_recap':
      return resolveAbsoluteUrl(payload.certificateVerifyUrl || payload.eventUrl);
    case 'community_milestone':
    case 'earned_badge':
      return null;
  }
}

export function buildLinkedInShareUrl(shareUrl: string): string {
  const safeUrl = resolveAbsoluteUrl(shareUrl);
  return `https://www.linkedin.com/sharing/share-offsite/?url=${encodeURIComponent(safeUrl)}`;
}

export function buildFacebookShareUrl(shareUrl: string, quote?: string): string {
  const safeUrl = resolveAbsoluteUrl(shareUrl);
  const base = `https://www.facebook.com/sharer/sharer.php?u=${encodeURIComponent(safeUrl)}`;
  const trimmedQuote = quote?.trim();
  if (!trimmedQuote) return base;
  return `${base}&quote=${encodeURIComponent(trimmedQuote)}`;
}

export function buildShareCaption(
  payload: ShareCardPayload,
  visibility?: Partial<ShareCardVisibilityOptions>,
): string {
  const merged = { ...defaultShareCardVisibility(payload.type), ...visibility };
  const url = getShareTargetUrl(payload);

  switch (payload.type) {
    case 'attendance_certificate': {
      const codeClause =
        merged.showVerificationCode && payload.certificateCode
          ? ` Verification code: ${payload.certificateCode}.`
          : '';
      return `Verified attendance at "${payload.eventTitle}" with FCAJ Da Nang.${codeClause} Verify: ${url} #FCAJDaNang #AWSCommunity`;
    }
    case 'speaker_certificate': {
      const topicClause =
        merged.showTopicTitle && payload.topicTitle?.trim()
          ? ` Topic: "${payload.topicTitle.trim()}".`
          : '';
      const codeClause =
        merged.showVerificationCode && payload.certificateCode
          ? ` Verification code: ${payload.certificateCode}.`
          : '';
      return `Honored to speak at "${payload.eventTitle}" with FCAJ Da Nang.${topicClause}${codeClause} Verify: ${url} #FCAJDaNang #AWSCommunity`;
    }
    case 'event_recap': {
      const statsParts: string[] = [];
      if (merged.showActivityStats) {
        if (payload.talks.length > 0) {
          statsParts.push(`${payload.talks.length} talk${payload.talks.length === 1 ? '' : 's'}`);
        }
        if (payload.questionsAskedCount > 0) {
          statsParts.push(`${payload.questionsAskedCount} Q&A`);
        }
        if (payload.badgesEarnedCount > 0) {
          statsParts.push(`${payload.badgesEarnedCount} badge${payload.badgesEarnedCount === 1 ? '' : 's'}`);
        }
      }
      const statsClause = statsParts.length > 0 ? ` (${statsParts.join(' · ')})` : '';
      return `My ${payload.roleSummary} recap from "${payload.eventTitle}" at FCAJ Da Nang${statsClause}. ${url} #FCAJDaNang #AWSCommunity`;
    }
    case 'community_milestone':
      return `Reached "${payload.milestoneLabel}" (${payload.metricValue}) in the FCAJ Da Nang community! ${url} #FCAJDaNang #AWSCommunity`;
    case 'earned_badge':
      return `Earned the "${payload.badgeName}" badge with FCAJ Da Nang — ${payload.badgeDescription} ${url} #FCAJDaNang #AWSCommunity`;
  }
}

function getRecipientName(payload: ShareCardPayload): string | null {
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
      return payload.recipientName.trim() || null;
    case 'event_recap':
    case 'community_milestone':
    case 'earned_badge':
      return payload.recipientName?.trim() || null;
  }
}

function defaultTextWidthEstimator(text: string, font: string): number {
  const match = /(\d+(?:\.\d+)?)px/.exec(font);
  const px = match ? Number(match[1]) : 24;
  return text.length * px * 0.54;
}

function formatSingleDate(iso?: string | null): string | null {
  if (!iso) return null;
  return displayDayInVietnamTime(iso);
}

function buildDisplayHeadline(payload: ShareCardPayload): string {
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
    case 'event_recap':
      return payload.eventTitle;
    case 'community_milestone':
      return payload.milestoneLabel;
    case 'earned_badge':
      return payload.badgeName;
  }
}

function buildDisplayAccentLabel(payload: ShareCardPayload): string {
  switch (payload.type) {
    case 'attendance_certificate':
      return 'ATTENDANCE CERTIFICATE';
    case 'speaker_certificate':
      return 'SPEAKER CERTIFICATE';
    case 'event_recap':
      return 'PERSONAL EVENT RECAP';
    case 'community_milestone':
      return 'COMMUNITY MILESTONE';
    case 'earned_badge':
      return 'COMMUNITY ACHIEVEMENT';
  }
}

function buildDisplayDateLine(
  payload: ShareCardPayload,
  visibility: ShareCardVisibilityOptions,
): string | null {
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
      if (!visibility.showDate) return null;
      return formatDateRange(payload.eventStartsAt, payload.eventEndsAt);
    case 'event_recap':
      if (!visibility.showDate || !payload.eventStartsAt) return null;
      return payload.eventEndsAt
        ? formatDateRange(payload.eventStartsAt, payload.eventEndsAt)
        : formatSingleDate(payload.eventStartsAt);
    case 'community_milestone': {
      if (!visibility.showAwardedDate) return null;
      const d = formatSingleDate(payload.achievedAt);
      return d ? `Achieved ${d}` : null;
    }
    case 'earned_badge': {
      if (!visibility.showAwardedDate) return null;
      const d = formatSingleDate(payload.awardedAt);
      return d ? `Awarded ${d}` : null;
    }
  }
}

export function computeShareCardLayout(
  payload: ShareCardPayload,
  options: ShareCardOptions,
  measureText: (text: string, font: string) => number = defaultTextWidthEstimator,
): ShareCardLayout {
  const { width, height } = SHARE_CARD_DIMENSIONS[options.format];
  const isSquare = options.format === 'square';
  const paddingX = isSquare ? 68 : 64;
  const paddingTop = isSquare ? 68 : 54;
  const paddingBottom = isSquare ? 52 : 44;

  const qrSize = isSquare ? 188 : 176;
  const qrPad = 16;
  const qrOuterSize = qrSize + qrPad * 2;
  const hasQr = options.visibility.showVerificationQr && Boolean(getQrTargetUrl(payload));
  const codeText =
    options.visibility.showVerificationCode &&
    (payload.type === 'attendance_certificate' ||
      payload.type === 'speaker_certificate' ||
      (payload.type === 'event_recap' && payload.certificateCode))
      ? payload.type === 'event_recap'
        ? payload.certificateCode ?? null
        : payload.certificateCode
      : null;

  const rightColWidth = !isSquare && (hasQr || codeText) ? qrOuterSize + 36 : 0;
  const contentWidth = width - paddingX * 2 - rightColWidth;

  const headlineFontSize = isSquare ? 48 : 42;
  const headlineLineHeight = Math.round(headlineFontSize * 1.28);
  const headlineFont = `700 ${headlineFontSize}px Geist, "Noto Sans", system-ui, sans-serif`;

  const headlineLines = wrapShareCardText(
    buildDisplayHeadline(payload),
    contentWidth,
    (v) => measureText(v, headlineFont),
    MAX_HEADLINE_LINES,
  );

  // Header emblem + pill occupy top ~92px.
  const headlineStartY = paddingTop + (isSquare ? 124 : 96);
  const headlineBottomY = headlineStartY + (headlineLines.length - 1) * headlineLineHeight;

  let cursorY = headlineBottomY + (isSquare ? 46 : 36);

  // Optional topic line for speaker certificate or metric headline for milestone
  const topicFont = isSquare
    ? '600 26px Geist, "Noto Sans", system-ui, sans-serif'
    : '600 22px Geist, "Noto Sans", system-ui, sans-serif';
  let topicLines: string[] = [];
  let topicStartY: number | null = null;
  if (payload.type === 'speaker_certificate' && options.visibility.showTopicTitle && payload.topicTitle?.trim()) {
    topicLines = wrapShareCardText(
      `Talk: ${payload.topicTitle.trim()}`,
      contentWidth,
      (v) => measureText(v, topicFont),
      MAX_TOPIC_LINES,
    );
    topicStartY = cursorY;
    cursorY += topicLines.length * (isSquare ? 36 : 30) + 12;
  }

  // Optional recipient line
  const rawRecipient = getRecipientName(payload);
  const recipientLine =
    options.visibility.showRecipientName && rawRecipient
      ? payload.type === 'attendance_certificate' || payload.type === 'speaker_certificate'
        ? `Issued to ${rawRecipient}`
        : rawRecipient
      : null;
  let recipientY: number | null = null;
  if (recipientLine) {
    recipientY = cursorY;
    cursorY += isSquare ? 42 : 34;
  }

  // Optional date line
  const dateLine = buildDisplayDateLine(payload, options.visibility);
  let dateY: number | null = null;
  if (dateLine) {
    dateY = cursorY;
    cursorY += isSquare ? 38 : 30;
  }

  // Stats tiles (recap & community milestone)
  const stats: ShareCardStatItem[] = [];
  if (payload.type === 'event_recap') {
    stats.push({ label: 'Role', value: payload.roleSummary });
    if (options.visibility.showCheckInStatus) {
      stats.push({ label: 'Attendance', value: payload.checkedIn ? 'Checked in' : 'Registered' });
    }
    if (options.visibility.showActivityStats) {
      stats.push({
        label: 'Talks / Q&A',
        value: `${payload.talks.length} · ${payload.questionsAskedCount}`,
      });
      stats.push({ label: 'Badges', value: String(payload.badgesEarnedCount) });
    }
  } else if (payload.type === 'community_milestone') {
    stats.push({ label: 'Milestone reached', value: payload.metricValue });
  }

  let statsY: number | null = null;
  const statsBoxHeight = isSquare ? 96 : 82;
  if (stats.length > 0) {
    statsY = cursorY + 6;
    cursorY = statsY + statsBoxHeight + 18;
  }

  // Optional description (earned badge / community milestone)
  const descFont = isSquare
    ? '400 24px Geist, "Noto Sans", system-ui, sans-serif'
    : '400 20px Geist, "Noto Sans", system-ui, sans-serif';
  let descriptionLines: string[] = [];
  let descriptionStartY: number | null = null;
  const rawDesc =
    payload.type === 'earned_badge' && options.visibility.showDescription
      ? payload.badgeDescription
      : payload.type === 'community_milestone' && options.visibility.showDescription
        ? payload.subtitle ?? ''
        : '';
  if (rawDesc.trim()) {
    descriptionLines = wrapShareCardText(
      rawDesc,
      contentWidth,
      (v) => measureText(v, descFont),
      MAX_DESCRIPTION_LINES,
    );
    descriptionStartY = cursorY + 8;
  }

  const footerBaseline = height - paddingBottom;

  // QR box placement
  let qrBox: ShareCardRect | null = null;
  let codeY: number | null = null;
  if (hasQr) {
    if (isSquare) {
      const boxY = Math.max(cursorY + 20, footerBaseline - qrOuterSize - 68);
      qrBox = {
        x: paddingX,
        y: boxY,
        width: qrOuterSize,
        height: qrOuterSize,
      };
      if (codeText) {
        codeY = boxY + Math.round(qrOuterSize / 2) + 8;
      }
    } else {
      const boxX = width - paddingX - qrOuterSize;
      const boxY = Math.round((height - qrOuterSize - 44) / 2);
      qrBox = {
        x: boxX,
        y: boxY,
        width: qrOuterSize,
        height: qrOuterSize,
      };
      if (codeText) {
        codeY = boxY + qrOuterSize + 30;
      }
    }
  } else if (codeText) {
    codeY = isSquare ? footerBaseline - 64 : Math.round(height / 2);
  }

  return {
    format: options.format,
    width,
    height,
    paddingX,
    paddingTop,
    paddingBottom,
    accentLabel: buildDisplayAccentLabel(payload),
    headlineFont,
    headlineFontSize,
    headlineLineHeight,
    headlineLines,
    headlineStartY,
    headlineBottomY,
    recipientLine,
    recipientY,
    dateLine,
    dateY,
    topicLines,
    topicStartY,
    stats,
    statsY,
    statsBoxHeight,
    descriptionLines,
    descriptionStartY,
    hasQr,
    qrBox,
    qrSize,
    codeText,
    codeY,
    footerBaseline,
    footerLeftText: 'FCAJ Da Nang · AWS First Cloud AI Journey',
    footerRightText: getQrTargetUrl(payload)
      ? 'Verify at fcaj.danang'
      : 'First Cloud AI Journey Community',
  };
}

function readThemeTokens(type: ShareCardType): ShareCardThemeTokens {
  const styles =
    typeof window !== 'undefined' && typeof document !== 'undefined'
      ? getComputedStyle(document.documentElement)
      : null;
  const pick = (name: string, fallback: string): string => {
    const val = styles?.getPropertyValue(name).trim();
    return val || fallback;
  };

  const base: Omit<ShareCardThemeTokens, 'accentBg' | 'accentText' | 'accentBorder' | 'stripeColor'> = {
    surfaceBase: pick('--color-surface-base', '#ffffff'),
    surfaceMuted: pick('--color-surface-muted', '#f5f5f5'),
    borderHairline: pick('--color-border-hairline', '#e5e5e5'),
    borderDefault: pick('--color-border-default', '#d4d4d4'),
    textStrong: pick('--color-text-strong', '#0a0a0a'),
    textDefault: pick('--color-text-default', '#171717'),
    textMuted: pick('--color-text-muted', '#525252'),
    textSubtle: pick('--color-text-subtle', '#737373'),
    textInverse: pick('--color-text-inverse', '#ffffff'),
    actionPrimary: pick('--color-action-primary', '#171717'),
  };

  switch (type) {
    case 'attendance_certificate':
      return {
        ...base,
        accentBg: base.actionPrimary,
        accentText: base.textInverse,
        accentBorder: base.actionPrimary,
        stripeColor: pick('--color-status-success-text', '#008236'),
      };
    case 'speaker_certificate':
      return {
        ...base,
        accentBg: pick('--color-status-warning-surface', '#fffbeb'),
        accentText: pick('--color-status-warning-text', '#a65f00'),
        accentBorder: pick('--color-status-warning-border', '#fee685'),
        stripeColor: pick('--color-status-warning-text', '#a65f00'),
      };
    case 'event_recap':
      return {
        ...base,
        accentBg: pick('--color-status-info-surface', '#eff6ff'),
        accentText: pick('--color-status-info-text', '#1447e6'),
        accentBorder: pick('--color-status-info-border', '#bedbff'),
        stripeColor: pick('--color-status-info-text', '#1447e6'),
      };
    case 'community_milestone':
      return {
        ...base,
        accentBg: pick('--color-format-hybrid-surface', '#f0fdfa'),
        accentText: pick('--color-format-hybrid-text', '#00786f'),
        accentBorder: pick('--color-format-hybrid-border', '#96f7e4'),
        stripeColor: pick('--color-format-hybrid-text', '#00786f'),
      };
    case 'earned_badge':
      return {
        ...base,
        accentBg: pick('--color-format-online-surface', '#f5f3ff'),
        accentText: pick('--color-format-online-text', '#7008e7'),
        accentBorder: pick('--color-format-online-border', '#ddd6ff'),
        stripeColor: pick('--color-format-online-text', '#7008e7'),
      };
  }
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const radius = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.arcTo(x + w, y, x + w, y + radius, radius);
  ctx.lineTo(x + w, y + h - radius);
  ctx.arcTo(x + w, y + h, x + w - radius, y + h, radius);
  ctx.lineTo(x + radius, y + h);
  ctx.arcTo(x, y + h, x, y + h - radius, radius);
  ctx.lineTo(x, y + radius);
  ctx.arcTo(x, y, x + radius, y, radius);
  ctx.closePath();
}

function drawFcajGeometricEmblem(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  size: number,
  tokens: ShareCardThemeTokens,
): void {
  ctx.save();
  drawRoundedRect(ctx, x, y, size, size, 10);
  ctx.fillStyle = tokens.actionPrimary;
  ctx.fill();

  // Isometric hexagon / cloud node emblem in crisp white + stripe accent
  const cx = x + size / 2;
  const cy = y + size / 2;
  const r = size * 0.28;
  ctx.strokeStyle = tokens.textInverse;
  ctx.lineWidth = 2.4;
  ctx.beginPath();
  for (let i = 0; i < 6; i += 1) {
    const angle = (Math.PI / 3) * i - Math.PI / 6;
    const px = cx + r * Math.cos(angle);
    const py = cy + r * Math.sin(angle);
    if (i === 0) ctx.moveTo(px, py);
    else ctx.lineTo(px, py);
  }
  ctx.closePath();
  ctx.stroke();

  ctx.fillStyle = tokens.stripeColor;
  ctx.beginPath();
  ctx.arc(cx, cy, size * 0.09, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

export async function waitForFontsReady(timeoutMs = 500): Promise<void> {
  if (typeof document === 'undefined') return;
  const fontSet = (document as Document & { fonts?: FontFaceSet }).fonts;
  if (!fontSet?.ready) return;
  let timerId: ReturnType<typeof setTimeout> | null = null;
  try {
    await Promise.race([
      fontSet.ready.then(() => undefined),
      new Promise<void>((resolve) => {
        timerId = setTimeout(resolve, timeoutMs);
      }),
    ]);
  } catch {
    // FontFaceSet rejection should never block image export.
  } finally {
    if (timerId !== null) clearTimeout(timerId);
  }
}

export async function serializeQrSvgToImage(qrSvgElement: SVGSVGElement): Promise<HTMLImageElement> {
  const clone = qrSvgElement.cloneNode(true) as SVGSVGElement;
  if (!clone.getAttribute('xmlns')) {
    clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
  }
  const markup = new XMLSerializer().serializeToString(clone);
  const svgUrl = URL.createObjectURL(new Blob([markup], { type: 'image/svg+xml' }));
  try {
    const image = new Image();
    await new Promise<void>((resolve, reject) => {
      image.onload = () => resolve();
      image.onerror = () => reject(new Error('QR image unavailable'));
      image.src = svgUrl;
    });
    return image;
  } finally {
    URL.revokeObjectURL(svgUrl);
  }
}

export async function renderShareCardToBlob(
  payload: ShareCardPayload,
  options: ShareCardOptions,
  qrSvgElement?: SVGSVGElement | null,
): Promise<Blob> {
  await waitForFontsReady(500);

  const canvas = document.createElement('canvas');
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    throw new Error('Canvas 2D rendering is unavailable in this browser.');
  }

  const dims = SHARE_CARD_DIMENSIONS[options.format];
  canvas.width = dims.width;
  canvas.height = dims.height;

  const layout = computeShareCardLayout(payload, options, (text, font) => {
    ctx.font = font;
    return ctx.measureText(text).width;
  });
  const tokens = readThemeTokens(payload.type);

  // 1. Paper surface + outer frame + subtle accent bar
  ctx.fillStyle = tokens.surfaceBase;
  ctx.fillRect(0, 0, layout.width, layout.height);

  ctx.fillStyle = tokens.stripeColor;
  ctx.fillRect(0, 0, layout.width, 8);

  // Subtle decorative editorial grid arcs in top-right background
  ctx.save();
  ctx.strokeStyle = tokens.borderHairline;
  ctx.lineWidth = 1;
  const arcOriginX = layout.width - 60;
  const arcOriginY = 60;
  for (const radius of [120, 190, 260]) {
    ctx.beginPath();
    ctx.arc(arcOriginX, arcOriginY, radius, 0, Math.PI * 2);
    ctx.stroke();
  }
  ctx.restore();

  // Outer subtle border inset
  ctx.strokeStyle = tokens.borderDefault;
  ctx.lineWidth = 2;
  ctx.strokeRect(16, 20, layout.width - 32, layout.height - 36);

  // 2. Top header brand lockup + archetype pill
  const emblemSize = 44;
  drawFcajGeometricEmblem(ctx, layout.paddingX, layout.paddingTop, emblemSize, tokens);

  ctx.fillStyle = tokens.textStrong;
  ctx.font = '600 18px Geist, "Noto Sans", system-ui, sans-serif';
  ctx.fillText('FCAJ DA NANG', layout.paddingX + emblemSize + 14, layout.paddingTop + 19);
  ctx.fillStyle = tokens.textMuted;
  ctx.font = '500 14px "Geist Mono", ui-monospace, monospace';
  ctx.fillText('FIRST CLOUD AI JOURNEY', layout.paddingX + emblemSize + 14, layout.paddingTop + 40);

  // Archetype pill badge
  const pillFont = '600 14px "Geist Mono", ui-monospace, monospace';
  ctx.font = pillFont;
  const pillTextWidth = ctx.measureText(layout.accentLabel).width;
  const pillW = pillTextWidth + 28;
  const pillH = 34;
  const pillX =
    layout.format === 'landscape'
      ? layout.paddingX + 278
      : layout.width - layout.paddingX - pillW;
  const pillY = layout.paddingTop + 5;

  drawRoundedRect(ctx, pillX, pillY, pillW, pillH, 999);
  ctx.fillStyle = tokens.accentBg;
  ctx.fill();
  ctx.strokeStyle = tokens.accentBorder;
  ctx.lineWidth = 1.5;
  ctx.stroke();

  ctx.fillStyle = tokens.accentText;
  ctx.font = pillFont;
  ctx.fillText(layout.accentLabel, pillX + 14, pillY + 22);

  // 3. Primary headline (max 3 wrapped Vietnamese-safe lines)
  ctx.fillStyle = tokens.textStrong;
  ctx.font = layout.headlineFont;
  layout.headlineLines.forEach((line, idx) => {
    ctx.fillText(
      line,
      layout.paddingX,
      layout.headlineStartY + idx * layout.headlineLineHeight,
    );
  });

  // 4. Optional speaker topic lines
  if (layout.topicLines.length > 0 && layout.topicStartY !== null) {
    const topicLineH = layout.format === 'square' ? 36 : 30;
    ctx.fillStyle = tokens.stripeColor;
    ctx.font =
      layout.format === 'square'
        ? '600 26px Geist, "Noto Sans", system-ui, sans-serif'
        : '600 22px Geist, "Noto Sans", system-ui, sans-serif';
    layout.topicLines.forEach((line, idx) => {
      ctx.fillText(line, layout.paddingX, layout.topicStartY! + idx * topicLineH);
    });
  }

  // 5. Recipient line & Date line
  if (layout.recipientLine && layout.recipientY !== null) {
    ctx.fillStyle = tokens.textDefault;
    ctx.font =
      layout.format === 'square'
        ? '600 26px Geist, "Noto Sans", system-ui, sans-serif'
        : '600 22px Geist, "Noto Sans", system-ui, sans-serif';
    ctx.fillText(layout.recipientLine, layout.paddingX, layout.recipientY);
  }

  if (layout.dateLine && layout.dateY !== null) {
    ctx.fillStyle = tokens.textMuted;
    ctx.font =
      layout.format === 'square'
        ? '500 20px "Geist Mono", ui-monospace, monospace'
        : '500 18px "Geist Mono", ui-monospace, monospace';
    ctx.fillText(layout.dateLine, layout.paddingX, layout.dateY);
  }

  // 6. Stats KPI cards (recap & community milestone)
  if (layout.stats.length > 0 && layout.statsY !== null) {
    const gap = 14;
    const availW = layout.width - layout.paddingX * 2 - (layout.format === 'landscape' && layout.qrBox ? layout.qrBox.width + 36 : 0);
    const tileW = Math.floor((availW - gap * (layout.stats.length - 1)) / layout.stats.length);
    layout.stats.forEach((item, idx) => {
      const tx = layout.paddingX + idx * (tileW + gap);
      drawRoundedRect(ctx, tx, layout.statsY!, tileW, layout.statsBoxHeight, 10);
      ctx.fillStyle = tokens.surfaceMuted;
      ctx.fill();
      ctx.strokeStyle = tokens.borderHairline;
      ctx.lineWidth = 1.5;
      ctx.stroke();

      ctx.fillStyle = tokens.textMuted;
      ctx.font = '500 14px Geist, "Noto Sans", system-ui, sans-serif';
      ctx.fillText(item.label, tx + 14, layout.statsY! + 26);

      ctx.fillStyle = tokens.textStrong;
      ctx.font =
        layout.stats.length === 1
          ? '700 30px Geist, "Noto Sans", system-ui, sans-serif'
          : '700 21px Geist, "Noto Sans", system-ui, sans-serif';
      ctx.fillText(item.value, tx + 14, layout.statsY! + (layout.statsBoxHeight - 18));
    });
  }

  // 7. Description lines (badge & milestone)
  if (layout.descriptionLines.length > 0 && layout.descriptionStartY !== null) {
    const descLineH = layout.format === 'square' ? 34 : 28;
    ctx.fillStyle = tokens.textMuted;
    ctx.font =
      layout.format === 'square'
        ? '400 24px Geist, "Noto Sans", system-ui, sans-serif'
        : '400 20px Geist, "Noto Sans", system-ui, sans-serif';
    layout.descriptionLines.forEach((line, idx) => {
      ctx.fillText(line, layout.paddingX, layout.descriptionStartY! + idx * descLineH);
    });
  }

  // 8. Verification QR box + Code
  if (layout.hasQr && layout.qrBox) {
    const box = layout.qrBox;
    drawRoundedRect(ctx, box.x, box.y, box.width, box.height, 12);
    ctx.fillStyle = '#ffffff';
    ctx.fill();
    ctx.strokeStyle = tokens.borderDefault;
    ctx.lineWidth = 1.5;
    ctx.stroke();

    const inset = (box.width - layout.qrSize) / 2;
    let drewQr = false;
    if (qrSvgElement) {
      try {
        const qrImg = await serializeQrSvgToImage(qrSvgElement);
        ctx.drawImage(qrImg, box.x + inset, box.y + inset, layout.qrSize, layout.qrSize);
        drewQr = true;
      } catch {
        drewQr = false;
      }
    }

    if (!drewQr) {
      ctx.fillStyle = tokens.surfaceMuted;
      ctx.fillRect(box.x + inset, box.y + inset, layout.qrSize, layout.qrSize);
      ctx.fillStyle = tokens.textMuted;
      ctx.textAlign = 'center';
      ctx.font = '600 15px "Geist Mono", ui-monospace, monospace';
      ctx.fillText('VERIFIED', box.x + box.width / 2, box.y + box.height / 2 + 5);
      ctx.textAlign = 'left';
    }
  }

  if (layout.codeText && layout.codeY !== null) {
    ctx.fillStyle = tokens.textStrong;
    ctx.font = '600 16px "Geist Mono", ui-monospace, monospace';
    if (layout.qrBox && layout.format === 'landscape') {
      ctx.textAlign = 'center';
      ctx.fillText(layout.codeText, layout.qrBox.x + layout.qrBox.width / 2, layout.codeY);
      ctx.textAlign = 'left';
    } else if (layout.qrBox && layout.format === 'square') {
      ctx.fillText(layout.codeText, layout.qrBox.x + layout.qrBox.width + 24, layout.codeY);
    } else {
      ctx.fillText(`Code: ${layout.codeText}`, layout.paddingX, layout.codeY);
    }
  }

  // 9. Footer baseline rule & brand labels
  const dividerY = layout.footerBaseline - 34;
  ctx.strokeStyle = tokens.borderHairline;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.moveTo(layout.paddingX, dividerY);
  ctx.lineTo(layout.width - layout.paddingX, dividerY);
  ctx.stroke();

  ctx.fillStyle = tokens.textMuted;
  ctx.font = '500 16px Geist, "Noto Sans", system-ui, sans-serif';
  ctx.fillText(layout.footerLeftText, layout.paddingX, layout.footerBaseline);

  ctx.fillStyle = tokens.textSubtle;
  ctx.font = '500 15px "Geist Mono", ui-monospace, monospace';
  ctx.textAlign = 'right';
  ctx.fillText(layout.footerRightText, layout.width - layout.paddingX, layout.footerBaseline);
  ctx.textAlign = 'left';

  const blob = await new Promise<Blob | null>((resolve) =>
    canvas.toBlob((result) => resolve(result), 'image/png'),
  );
  if (!blob) {
    throw new Error('Failed to encode share card PNG.');
  }
  return blob;
}
