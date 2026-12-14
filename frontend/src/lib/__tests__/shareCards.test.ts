import { describe, expect, it, vi } from 'vitest';
import {
  buildFacebookShareUrl,
  buildLinkedInShareUrl,
  buildShareCaption,
  buildShareCardFilename,
  computeShareCardLayout,
  defaultShareCardOptions,
  getShareCardCapabilities,
  renderShareCardToBlob,
  sanitizeShareCardSlug,
  waitForFontsReady,
  wrapShareCardText,
  type ShareCardPayload,
} from '../shareCards';

const ATTENDANCE_CERT_PAYLOAD: ShareCardPayload = {
  type: 'attendance_certificate',
  certificateCode: 'FCAJ-7K9M-2P4Q-8R3T-5VWX',
  recipientName: 'Nguyễn Trần Hoàng Anh',
  eventId: 'evt-1',
  eventTitle: 'Hội thảo Kiến trúc Đám mây & Trí tuệ Nhân tạo Đà Nẵng 2026',
  eventStartsAt: '2026-10-15T01:30:00Z',
  eventEndsAt: '2026-10-15T04:30:00Z',
  verifyUrl: 'https://fcaj.danang/certificates/FCAJ-7K9M-2P4Q-8R3T-5VWX',
};

const SPEAKER_CERT_PAYLOAD: ShareCardPayload = {
  type: 'speaker_certificate',
  certificateCode: 'FCAJ-SPK1-9988-7766-5544',
  recipientName: 'Lê Minh Tuấn',
  eventId: 'evt-2',
  eventTitle: 'AWS Serverless Workshop Đà Nẵng',
  topicTitle: 'Thiết kế Hệ thống Sự kiện Bất đồng bộ với EventBridge',
  eventStartsAt: '2026-11-02T02:00:00Z',
  eventEndsAt: '2026-11-02T05:00:00Z',
  verifyUrl: 'https://fcaj.danang/certificates/FCAJ-SPK1-9988-7766-5544',
};

const RECAP_PAYLOAD: ShareCardPayload = {
  type: 'event_recap',
  eventId: 'evt-3',
  eventTitle: 'FCAJ Cloud Builders Meetup #12',
  eventStartsAt: '2026-11-10T01:00:00Z',
  eventEndsAt: '2026-11-10T04:00:00Z',
  recipientName: 'Phạm Thu Hà',
  roleSummary: 'Speaker & Attendee',
  checkedIn: true,
  questionsAskedCount: 4,
  talks: [{ topicTitle: 'Rust on AWS Lambda', role: 'speaker' }],
  badgesEarnedCount: 2,
  eventUrl: 'https://fcaj.danang/events/evt-3',
  certificateVerifyUrl: 'https://fcaj.danang/certificates/FCAJ-1111-2222-3333-4444',
  certificateCode: 'FCAJ-1111-2222-3333-4444',
};

const MILESTONE_PAYLOAD: ShareCardPayload = {
  type: 'community_milestone',
  milestoneSlug: '5th-meetup',
  milestoneLabel: '5th Meetup Attended',
  metricValue: '5 events',
  recipientName: 'Đỗ Quang Huy',
  achievedAt: '2026-11-20T10:00:00Z',
  subtitle: 'Consistent member across FCAJ Da Nang meetups & labs',
  profileUrl: 'https://fcaj.danang/me/engagement',
};

const BADGE_PAYLOAD: ShareCardPayload = {
  type: 'earned_badge',
  badgeSlug: 'first-talk',
  badgeName: 'First Community Talk',
  badgeDescription: 'Delivered an approved technical session for FCAJ Da Nang.',
  iconKey: 'mic',
  recipientName: 'Võ Thị Mai',
  awardedAt: '2026-11-21T08:00:00Z',
  profileUrl: 'https://fcaj.danang/me/engagement',
};

describe('shareCards pure layout and formatting engine', () => {
  it('wraps long Vietnamese titles into at most 3 lines with ellipsis truncation', () => {
    const longTitle =
      'Hội thảo Kiến trúc Đám mây Hiện đại, Bảo mật Zero-Trust, Tối ưu Chi phí & Ứng dụng Trí tuệ Nhân tạo Sinh tạo tại Đà Nẵng Năm 2026';
    const lines = wrapShareCardText(longTitle, 520, (v) => v.length * 19, 3);
    expect(lines.length).toBeLessThanOrEqual(3);
    expect(lines[lines.length - 1].endsWith('…')).toBe(true);
    for (const line of lines) {
      expect(line.length * 19).toBeLessThanOrEqual(520 + 25);
    }
  });

  it('breaks oversized unbroken tokens without exceeding line budget', () => {
    const lines = wrapShareCardText('SuperLongUnbrokenIdentifierStringWithoutSpaces', 140, (v) => v.length * 14, 2);
    expect(lines).toHaveLength(2);
    expect(lines[1].endsWith('…')).toBe(true);
  });

  it('computes non-overlapping layouts for all 5 archetypes in both 1200x630 and 1080x1080', () => {
    const allPayloads: ShareCardPayload[] = [
      ATTENDANCE_CERT_PAYLOAD,
      SPEAKER_CERT_PAYLOAD,
      RECAP_PAYLOAD,
      MILESTONE_PAYLOAD,
      BADGE_PAYLOAD,
    ];

    for (const payload of allPayloads) {
      for (const format of ['landscape', 'square'] as const) {
        const opts = defaultShareCardOptions(payload.type, format);
        const layout = computeShareCardLayout(payload, opts);

        if (format === 'landscape') {
          expect(layout.width).toBe(1200);
          expect(layout.height).toBe(630);
        } else {
          expect(layout.width).toBe(1080);
          expect(layout.height).toBe(1080);
        }

        expect(layout.headlineLines.length).toBeGreaterThanOrEqual(1);
        expect(layout.headlineLines.length).toBeLessThanOrEqual(3);
        expect(layout.headlineLineHeight).toBeGreaterThanOrEqual(
          Math.round(layout.headlineFontSize * 1.24),
        );
        expect(layout.footerBaseline).toBeLessThan(layout.height);
        expect(layout.height - layout.footerBaseline).toBeGreaterThanOrEqual(40);
        expect(layout.headlineBottomY).toBeLessThan(layout.footerBaseline - 40);

        if (layout.qrBox) {
          expect(layout.qrBox.x + layout.qrBox.width).toBeLessThanOrEqual(layout.width);
          expect(layout.qrBox.y + layout.qrBox.height).toBeLessThanOrEqual(layout.footerBaseline);
        }
      }
    }
  });

  it('respects privacy field toggles when computing layout and capabilities', () => {
    const opts = defaultShareCardOptions('speaker_certificate', 'landscape');
    opts.visibility.showRecipientName = false;
    opts.visibility.showDate = false;
    opts.visibility.showVerificationQr = false;
    opts.visibility.showVerificationCode = false;
    opts.visibility.showTopicTitle = false;

    const layout = computeShareCardLayout(SPEAKER_CERT_PAYLOAD, opts);
    expect(layout.recipientLine).toBeNull();
    expect(layout.dateLine).toBeNull();
    expect(layout.hasQr).toBe(false);
    expect(layout.qrBox).toBeNull();
    expect(layout.codeText).toBeNull();
    expect(layout.topicLines).toEqual([]);

    const caps = getShareCardCapabilities(SPEAKER_CERT_PAYLOAD);
    expect(caps.hasTopicTitle).toBe(true);
    expect(caps.hasVerificationQr).toBe(true);
    expect(caps.hasVerificationCode).toBe(true);
  });

  it('omits recap stats & check-in badge when toggled off', () => {
    const opts = defaultShareCardOptions('event_recap', 'landscape');
    opts.visibility.showCheckInStatus = false;
    opts.visibility.showActivityStats = false;
    const layout = computeShareCardLayout(RECAP_PAYLOAD, opts);
    expect(layout.stats).toHaveLength(1);
    expect(layout.stats[0]).toEqual({ label: 'Role', value: 'Speaker & Attendee' });
  });

  it('sanitizes Vietnamese slugs and generates stable fcaj-<type>-<slug>.png filenames', () => {
    expect(sanitizeShareCardSlug('Hội thảo Đám mây Đà Nẵng #1')).toBe('hoi-thao-dam-may-da-nang-1');
    expect(buildShareCardFilename(ATTENDANCE_CERT_PAYLOAD, 'landscape')).toBe(
      'fcaj-attendance-cert-hoi-thao-kien-truc-dam-may-tri-tue-nhan-tao-da.png',
    );
    expect(buildShareCardFilename(SPEAKER_CERT_PAYLOAD, 'square')).toBe(
      'fcaj-speaker-cert-aws-serverless-workshop-da-nang-square.png',
    );
    expect(buildShareCardFilename(BADGE_PAYLOAD, 'landscape')).toBe('fcaj-badge-first-talk.png');
    expect(buildShareCardFilename(MILESTONE_PAYLOAD, 'landscape')).toBe(
      'fcaj-milestone-5th-meetup.png',
    );
  });

  it('builds properly encoded LinkedIn/Facebook intent URLs and privacy-aware captions', () => {
    const shareUrl = 'https://fcaj.danang/certificates/FCAJ-7K9M-2P4Q-8R3T-5VWX?ref=share card';
    const li = buildLinkedInShareUrl(shareUrl);
    expect(li).toBe(
      `https://www.linkedin.com/sharing/share-offsite/?url=${encodeURIComponent(shareUrl)}`,
    );

    const fb = buildFacebookShareUrl(shareUrl, 'Verified credential!');
    expect(fb).toContain('https://www.facebook.com/sharer/sharer.php?u=');
    expect(fb).toContain(`&quote=${encodeURIComponent('Verified credential!')}`);

    const hiddenCodeCaption = buildShareCaption(ATTENDANCE_CERT_PAYLOAD, {
      showVerificationCode: false,
    });
    expect(hiddenCodeCaption).not.toContain('Verification code:');

    const fullSpeakerCaption = buildShareCaption(SPEAKER_CERT_PAYLOAD);
    expect(fullSpeakerCaption).toContain(SPEAKER_CERT_PAYLOAD.topicTitle!);
    expect(fullSpeakerCaption).toContain(SPEAKER_CERT_PAYLOAD.certificateCode);
  });

  it('renders a PNG Blob cleanly via mocked Canvas 2D and does not hang on missing fonts', async () => {
    await expect(waitForFontsReady(50)).resolves.toBeUndefined();

    const fillText = vi.fn();
    const drawImage = vi.fn();
    const fakeCtx = {
      font: '',
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 1,
      textAlign: 'left',
      measureText: (txt: string) => ({ width: txt.length * 10 }),
      fillRect: vi.fn(),
      strokeRect: vi.fn(),
      fillText,
      beginPath: vi.fn(),
      moveTo: vi.fn(),
      lineTo: vi.fn(),
      arcTo: vi.fn(),
      arc: vi.fn(),
      closePath: vi.fn(),
      fill: vi.fn(),
      stroke: vi.fn(),
      save: vi.fn(),
      restore: vi.fn(),
      drawImage,
    } as unknown as CanvasRenderingContext2D;

    const fakeBlob = new Blob(['png-bytes'], { type: 'image/png' });
    const fakeCanvas = {
      width: 0,
      height: 0,
      getContext: vi.fn(() => fakeCtx),
      toBlob: vi.fn((cb: (b: Blob | null) => void) => cb(fakeBlob)),
    } as unknown as HTMLCanvasElement;

    const origCreateElement = document.createElement.bind(document);
    const spy = vi.spyOn(document, 'createElement').mockImplementation((tagName: string) => {
      if (tagName.toLowerCase() === 'canvas') return fakeCanvas;
      return origCreateElement(tagName);
    });

    try {
      const opts = defaultShareCardOptions('attendance_certificate', 'landscape');
      opts.visibility.showVerificationQr = false;
      const result = await renderShareCardToBlob(ATTENDANCE_CERT_PAYLOAD, opts, null);
      expect(result).toBe(fakeBlob);
      expect(fakeCanvas.width).toBe(1200);
      expect(fakeCanvas.height).toBe(630);
      expect(fillText).toHaveBeenCalled();
    } finally {
      spy.mockRestore();
    }
  });
});
