import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  ATTRIBUTION_COOKIE_NAME,
  ATTRIBUTION_STORAGE_KEY,
  ATTRIBUTION_TTL_SECONDS,
  buildReferralShareUrl,
  buildRegistrationAttributionPayload,
  captureAttributionFromUrl,
  clearStoredAttribution,
  readStoredAttribution,
  sanitizeAttributionToken,
  sanitizeRefCode,
} from '../attribution';

describe('first-party attribution persistence & sanitization', () => {
  beforeEach(() => {
    window.sessionStorage.clear();
    clearStoredAttribution();
  });

  afterEach(() => {
    window.sessionStorage.clear();
    clearStoredAttribution();
  });

  it('does not write storage or cookies when URL has no attribution params', () => {
    const snap = captureAttributionFromUrl('/login', '?next=%2Fevents');
    expect(snap).toBeNull();
    expect(window.sessionStorage.length).toBe(0);
    expect(document.cookie).not.toContain(`${ATTRIBUTION_COOKIE_NAME}=`);
  });

  it('captures ?ref and ?utm_* params into sessionStorage and first-party cookie', () => {
    const now = 1_700_000_000_000;
    const snap = captureAttributionFromUrl(
      '/events/ev-123',
      '?ref=DUT_Club-2026!&utm_source=Facebook&utm_medium=Social&utm_campaign=Meetup_14&utm_content=Hero',
      now,
    );

    expect(snap).toEqual({
      ref_code: 'dut_club-2026',
      utm_source: 'facebook',
      utm_medium: 'social',
      utm_campaign: 'meetup_14',
      utm_content: 'hero',
      captured_at: now,
      landing_event_id: 'ev-123',
    });

    expect(window.sessionStorage.getItem(ATTRIBUTION_STORAGE_KEY)).toBeTruthy();
    expect(document.cookie).toContain(`${ATTRIBUTION_COOKIE_NAME}=`);

    // Bare navigation preserves stored snapshot cleanly.
    const preserved = captureAttributionFromUrl('/login', '', now + 10_000);
    expect(preserved?.ref_code).toBe('dut_club-2026');
  });

  it('recovers attribution from SameSite=Lax cookie when sessionStorage is empty (OIDC / new tab return)', () => {
    const now = Date.now();
    captureAttributionFromUrl('/events/ev-oidc', '?ref=gdg-danang&utm_source=linkedin', now);
    window.sessionStorage.clear();

    const recovered = readStoredAttribution(now + 5_000);
    expect(recovered?.ref_code).toBe('gdg-danang');
    expect(recovered?.utm_source).toBe('linkedin');
    expect(window.sessionStorage.getItem(ATTRIBUTION_STORAGE_KEY)).toBeTruthy();
  });

  it('replaces older snapshot on new ref/utm_source (last-touch) and expires after 7 days', () => {
    const t0 = 1_700_000_000_000;
    captureAttributionFromUrl('/events/ev-1', '?ref=first-club', t0);
    captureAttributionFromUrl('/events/ev-1', '?utm_source=linkedin&utm_campaign=q4', t0 + 60_000);

    const updated = readStoredAttribution(t0 + 120_000);
    expect(updated?.ref_code).toBeUndefined();
    expect(updated?.utm_source).toBe('linkedin');
    expect(updated?.utm_campaign).toBe('q4');

    const afterExpiry = readStoredAttribution(t0 + ATTRIBUTION_TTL_SECONDS * 1000 + 65_000);
    expect(afterExpiry).toBeNull();
  });

  it('strips malicious/formula inputs and builds clean share & registration payloads', () => {
    expect(sanitizeAttributionToken("=CMD|' /C calc'!A0", 64)).toBe('cmdccalca0');
    expect(sanitizeAttributionToken('<script>alert(1)</script>', 64)).toBe('scriptalert1script');
    expect(sanitizeRefCode('---bad')).toBeNull();
    expect(sanitizeRefCode('  AWS_Community-DN! ')).toBe('aws_community-dn');

    const now = Date.now();
    captureAttributionFromUrl('/events/ev-9', '?ref=aws-dn&utm_source=facebook', now);
    const payload = buildRegistrationAttributionPayload('friend_colleague', now + 1000);
    expect(payload).toEqual({
      ref_code: 'aws-dn',
      utm_source: 'facebook',
      self_reported_source: 'friend_colleague',
    });

    clearStoredAttribution();
    expect(buildRegistrationAttributionPayload(undefined, now + 1000)).toBeUndefined();

    const builtUrl = buildReferralShareUrl({
      origin: 'https://fcajdn.vn/',
      eventId: 'ev-9',
      code: '  DUT_AWS ',
      utmSource: 'Facebook',
      utmMedium: 'Social',
      utmCampaign: 'Meetup 15',
    });
    expect(builtUrl).toBe(
      'https://fcajdn.vn/events/ev-9?ref=dut_aws&utm_source=facebook&utm_medium=social&utm_campaign=meetup15',
    );
  });
});
