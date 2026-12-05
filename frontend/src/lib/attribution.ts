/**
 * First-party Discovery / Referral Attribution persistence & sanitization (`P2-F05`).
 *
 * - Captures `?ref=` and `?utm_*` params into `sessionStorage` (`fcaj_attr_v1`) AND a strictly
 *   first-party `SameSite=Lax` cookie (`fcaj_attr`, 7-day TTL, zero PII, <= 512 bytes) so
 *   attribution survives full-page external Google OIDC redirects and `/login` / `/register`.
 * - Never writes anything into `sessionStorage` or cookies when no attribution params exist.
 */

export const ATTRIBUTION_STORAGE_KEY = 'fcaj_attr_v1';
export const ATTRIBUTION_COOKIE_NAME = 'fcaj_attr';
export const ATTRIBUTION_TTL_SECONDS = 604_800; // 7 days
const ATTRIBUTION_TTL_MS = ATTRIBUTION_TTL_SECONDS * 1000;
const MAX_COOKIE_ENCODED_BYTES = 512;

export const SELF_REPORTED_SOURCE_OPTIONS = [
  { value: 'facebook_group', label: 'Facebook group' },
  { value: 'linkedin', label: 'LinkedIn' },
  { value: 'friend_colleague', label: 'Friend or colleague' },
  { value: 'university_club', label: 'University / Cloud Club' },
  { value: 'company_internal', label: 'Company / Workplace' },
  { value: 'aws_community_site', label: 'AWS Community website' },
  { value: 'search_engine', label: 'Search engine' },
  { value: 'previous_event', label: 'Previous FCAJ event' },
  { value: 'other', label: 'Other' },
] as const;

export type SelfReportedSourceValue = (typeof SELF_REPORTED_SOURCE_OPTIONS)[number]['value'];

export const PARTNER_CATEGORY_OPTIONS = [
  { value: 'ambassador', label: 'Ambassador' },
  { value: 'speaker', label: 'Speaker' },
  { value: 'university', label: 'University' },
  { value: 'community_partner', label: 'Community partner' },
  { value: 'sponsor', label: 'Sponsor' },
  { value: 'social_campaign', label: 'Social campaign' },
  { value: 'other', label: 'Other' },
] as const;

export type PartnerCategoryValue = (typeof PARTNER_CATEGORY_OPTIONS)[number]['value'];

export const SOURCE_CHANNEL_LABELS: Record<string, string> = {
  referral_code: 'Referral code',
  utm: 'UTM campaign',
  self_reported: 'Self-reported',
  direct_organic: 'Direct / organic',
};

export interface StoredAttributionSnapshot {
  ref_code?: string;
  utm_source?: string;
  utm_medium?: string;
  utm_campaign?: string;
  utm_content?: string;
  captured_at: number;
  landing_event_id?: string;
}

export interface RegistrationAttributionPayload {
  ref_code?: string;
  utm_source?: string;
  utm_medium?: string;
  utm_campaign?: string;
  utm_content?: string;
  self_reported_source?: SelfReportedSourceValue;
}

const VALID_SELF_REPORTED = new Set<string>(SELF_REPORTED_SOURCE_OPTIONS.map((o) => o.value));
const REF_SLUG_RE = /^[a-z0-9][a-z0-9_-]{1,39}$/;

export function sanitizeAttributionToken(raw: string | null | undefined, maxLen = 64): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed || maxLen <= 0) return null;
  const cleaned = trimmed.replace(/[^a-z0-9._-]/g, '').slice(0, maxLen);
  if (!cleaned || !/[a-z0-9]/.test(cleaned)) return null;
  return cleaned;
}

export function sanitizeRefCode(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed) return null;
  const cleaned = trimmed.replace(/[^a-z0-9_-]/g, '').slice(0, 40);
  return REF_SLUG_RE.test(cleaned) ? cleaned : null;
}

export function sanitizeSelfReportedSource(raw: string | null | undefined): SelfReportedSourceValue | null {
  if (typeof raw !== 'string') return null;
  const normalized = raw.trim().toLowerCase();
  return VALID_SELF_REPORTED.has(normalized) ? (normalized as SelfReportedSourceValue) : null;
}

function isSnapshotFresh(capturedAt: unknown, nowMs: number): capturedAt is number {
  return (
    typeof capturedAt === 'number' &&
    Number.isFinite(capturedAt) &&
    capturedAt > 0 &&
    nowMs - capturedAt <= ATTRIBUTION_TTL_MS
  );
}

function parseSnapshot(raw: string | null | undefined, nowMs: number): StoredAttributionSnapshot | null {
  if (!raw || raw.length > 2048) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    const obj = parsed as Record<string, unknown>;
    if (!isSnapshotFresh(obj.captured_at, nowMs)) return null;

    const ref_code = sanitizeRefCode(typeof obj.ref_code === 'string' ? obj.ref_code : null);
    const utm_source = sanitizeAttributionToken(typeof obj.utm_source === 'string' ? obj.utm_source : null, 64);
    const utm_medium = sanitizeAttributionToken(typeof obj.utm_medium === 'string' ? obj.utm_medium : null, 64);
    const utm_campaign = sanitizeAttributionToken(typeof obj.utm_campaign === 'string' ? obj.utm_campaign : null, 80);
    const utm_content = sanitizeAttributionToken(typeof obj.utm_content === 'string' ? obj.utm_content : null, 80);
    const landing_event_id =
      typeof obj.landing_event_id === 'string' && /^[a-zA-Z0-9_-]{1,64}$/.test(obj.landing_event_id)
        ? obj.landing_event_id
        : undefined;

    if (!ref_code && !utm_source && !utm_medium && !utm_campaign && !utm_content) {
      return null;
    }

    const snap: StoredAttributionSnapshot = { captured_at: obj.captured_at };
    if (ref_code) snap.ref_code = ref_code;
    if (utm_source) snap.utm_source = utm_source;
    if (utm_medium) snap.utm_medium = utm_medium;
    if (utm_campaign) snap.utm_campaign = utm_campaign;
    if (utm_content) snap.utm_content = utm_content;
    if (landing_event_id) snap.landing_event_id = landing_event_id;
    return snap;
  } catch {
    return null;
  }
}

function encodeCookieValue(snapshot: StoredAttributionSnapshot): string {
  const candidate: StoredAttributionSnapshot = { ...snapshot };
  let encoded = encodeURIComponent(JSON.stringify(candidate));
  if (encoded.length <= MAX_COOKIE_ENCODED_BYTES) return encoded;
  delete candidate.utm_content;
  encoded = encodeURIComponent(JSON.stringify(candidate));
  if (encoded.length <= MAX_COOKIE_ENCODED_BYTES) return encoded;
  delete candidate.utm_campaign;
  delete candidate.landing_event_id;
  return encodeURIComponent(JSON.stringify(candidate)).slice(0, MAX_COOKIE_ENCODED_BYTES);
}

function writeCookie(snapshot: StoredAttributionSnapshot): void {
  if (typeof document === 'undefined') return;
  try {
    const secure = typeof window !== 'undefined' && window.location.protocol === 'https:' ? '; Secure' : '';
    const value = encodeCookieValue(snapshot);
    document.cookie = `${ATTRIBUTION_COOKIE_NAME}=${value}; Path=/; SameSite=Lax; Max-Age=${ATTRIBUTION_TTL_SECONDS}${secure}`;
  } catch {
    // Cookie writes may be unavailable in restricted contexts.
  }
}

function readCookieRaw(): string | null {
  if (typeof document === 'undefined' || !document.cookie) return null;
  const parts = document.cookie.split(';');
  const prefix = `${ATTRIBUTION_COOKIE_NAME}=`;
  for (const part of parts) {
    const trimmed = part.trim();
    if (trimmed.startsWith(prefix)) {
      try {
        return decodeURIComponent(trimmed.slice(prefix.length));
      } catch {
        return null;
      }
    }
  }
  return null;
}

function writeSessionStorage(snapshot: StoredAttributionSnapshot): void {
  if (typeof window === 'undefined') return;
  try {
    window.sessionStorage.setItem(ATTRIBUTION_STORAGE_KEY, JSON.stringify(snapshot));
  } catch {
    // Storage may be unavailable or full.
  }
}

export function clearStoredAttribution(): void {
  if (typeof window !== 'undefined') {
    try {
      window.sessionStorage.removeItem(ATTRIBUTION_STORAGE_KEY);
    } catch {
      // ignore
    }
  }
  if (typeof document !== 'undefined') {
    try {
      const secure = typeof window !== 'undefined' && window.location.protocol === 'https:' ? '; Secure' : '';
      document.cookie = `${ATTRIBUTION_COOKIE_NAME}=; Path=/; SameSite=Lax; Max-Age=0${secure}`;
    } catch {
      // ignore
    }
  }
}

export function readStoredAttribution(nowMs = Date.now()): StoredAttributionSnapshot | null {
  if (typeof window !== 'undefined') {
    try {
      const fromSession = parseSnapshot(window.sessionStorage.getItem(ATTRIBUTION_STORAGE_KEY), nowMs);
      if (fromSession) return fromSession;
      if (window.sessionStorage.getItem(ATTRIBUTION_STORAGE_KEY) !== null) {
        window.sessionStorage.removeItem(ATTRIBUTION_STORAGE_KEY);
      }
    } catch {
      // ignore
    }
  }

  const fromCookie = parseSnapshot(readCookieRaw(), nowMs);
  if (fromCookie) {
    writeSessionStorage(fromCookie);
    return fromCookie;
  }

  return null;
}

function extractLandingEventId(pathname: string): string | undefined {
  const match = /^\/events\/([^/?#]+)$/.exec(pathname);
  return match?.[1];
}

export function captureAttributionFromUrl(
  pathname: string,
  search: string,
  nowMs = Date.now(),
): StoredAttributionSnapshot | null {
  if (!search || !search.includes('=')) {
    return readStoredAttribution(nowMs);
  }

  const params = new URLSearchParams(search);
  const ref_code = sanitizeRefCode(params.get('ref'));
  const utm_source = sanitizeAttributionToken(params.get('utm_source'), 64);
  const utm_medium = sanitizeAttributionToken(params.get('utm_medium'), 64);
  const utm_campaign = sanitizeAttributionToken(params.get('utm_campaign'), 80);
  const utm_content = sanitizeAttributionToken(params.get('utm_content'), 80);

  const hasPrimaryTouch = Boolean(ref_code || utm_source);
  const existing = readStoredAttribution(nowMs);
  if (!hasPrimaryTouch) {
    if (existing) return existing;
    if (!utm_medium && !utm_campaign && !utm_content) {
      return null;
    }
  }

  const snapshot: StoredAttributionSnapshot = { captured_at: nowMs };
  if (ref_code) snapshot.ref_code = ref_code;
  if (utm_source) snapshot.utm_source = utm_source;
  if (utm_medium) snapshot.utm_medium = utm_medium;
  if (utm_campaign) snapshot.utm_campaign = utm_campaign;
  if (utm_content) snapshot.utm_content = utm_content;
  const landingEventId = extractLandingEventId(pathname);
  if (landingEventId) snapshot.landing_event_id = landingEventId;

  writeSessionStorage(snapshot);
  writeCookie(snapshot);
  return snapshot;
}

export function buildRegistrationAttributionPayload(
  selfReportedSource?: string | null,
  nowMs = Date.now(),
): RegistrationAttributionPayload | undefined {
  const stored = readStoredAttribution(nowMs);
  const selfReported = sanitizeSelfReportedSource(selfReportedSource);

  const payload: RegistrationAttributionPayload = {};
  if (stored?.ref_code) payload.ref_code = stored.ref_code;
  if (stored?.utm_source) payload.utm_source = stored.utm_source;
  if (stored?.utm_medium) payload.utm_medium = stored.utm_medium;
  if (stored?.utm_campaign) payload.utm_campaign = stored.utm_campaign;
  if (stored?.utm_content) payload.utm_content = stored.utm_content;
  if (selfReported) payload.self_reported_source = selfReported;

  return Object.keys(payload).length > 0 ? payload : undefined;
}

export function buildReferralShareUrl(options: {
  origin: string;
  eventId?: string | null;
  code?: string | null;
  utmSource?: string | null;
  utmMedium?: string | null;
  utmCampaign?: string | null;
  utmContent?: string | null;
}): string {
  const baseOrigin = options.origin.replace(/\/+$/, '');
  const path = options.eventId ? `/events/${encodeURIComponent(options.eventId)}` : '/events';
  const params = new URLSearchParams();
  const cleanCode = sanitizeRefCode(options.code);
  const utmSource = sanitizeAttributionToken(options.utmSource, 64);
  const utmMedium = sanitizeAttributionToken(options.utmMedium, 64);
  const utmCampaign = sanitizeAttributionToken(options.utmCampaign, 80);
  const utmContent = sanitizeAttributionToken(options.utmContent, 80);

  if (cleanCode) params.set('ref', cleanCode);
  if (utmSource) params.set('utm_source', utmSource);
  if (utmMedium) params.set('utm_medium', utmMedium);
  if (utmCampaign) params.set('utm_campaign', utmCampaign);
  if (utmContent) params.set('utm_content', utmContent);

  const qs = params.toString();
  return qs ? `${baseOrigin}${path}?${qs}` : `${baseOrigin}${path}`;
}

export function formatSourceChannelLabel(channel: string): string {
  return SOURCE_CHANNEL_LABELS[channel] ?? channel;
}

export function formatPartnerCategoryLabel(category: string | null | undefined): string {
  if (!category) return '—';
  const found = PARTNER_CATEGORY_OPTIONS.find((o) => o.value === category);
  return found ? found.label : category;
}

export function formatSelfReportedLabel(sourceKey: string): string {
  const found = SELF_REPORTED_SOURCE_OPTIONS.find((o) => o.value === sourceKey);
  return found ? found.label : sourceKey;
}
