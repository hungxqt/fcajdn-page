import { describe, expect, it } from 'vitest';
import {
  buildDefaultCloneTitle,
  computeEffectiveSubmissionStatus,
  formatDurationLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  suggestClonedStartsAt,
} from '../format';

describe('format — Wave 2 cloning & speaker submission status helpers', () => {
  it('builds default clone title within 200 Unicode characters safely across Vietnamese diacritics', () => {
    expect(buildDefaultCloneTitle('Hội thảo Rust & AI')).toBe('Hội thảo Rust & AI (Bản sao)');

    const vietnamese200 = 'Sự kiện đặc biệt tại Đà Nẵng '.repeat(8); // > 200 chars
    const cloned = buildDefaultCloneTitle(vietnamese200);
    expect(cloned.endsWith(' (Bản sao)')).toBe(true);
    expect(Array.from(cloned).length).toBeLessThanOrEqual(200);
    expect(cloned.length).toBeLessThanOrEqual(200);
  });

  it('falls back cleanly when source title is empty or control-only', () => {
    expect(buildDefaultCloneTitle('   \t\n  ')).toBe('Bản sao sự kiện');
  });

  it('suggests a future datetime-local preserving weekday and wall-clock time', () => {
    const sourceStartsAt = '2026-11-10T02:30:00Z'; // Tuesday 09:30 Asia/Ho_Chi_Minh
    const nowMs = Date.parse('2026-11-18T03:00:00Z'); // Wednesday next week
    const suggested = suggestClonedStartsAt(sourceStartsAt, 'Asia/Ho_Chi_Minh', nowMs);
    // 2026-11-10 + 14 days = 2026-11-24T09:30 in Asia/Ho_Chi_Minh
    expect(suggested).toBe('2026-11-24T09:30');
  });

  it('formats event duration labels in Vietnamese', () => {
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T04:00:00Z')).toBe('2 giờ');
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T04:30:00Z')).toBe(
      '2 giờ 30 phút',
    );
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T02:45:00Z')).toBe('45 phút');
  });

  it('maps revision_requested and revoked speaker statuses accurately', () => {
    expect(submissionStatusLabel('revision_requested')).toBe('Cần chỉnh sửa');
    expect(submissionStatusLabel('revoked')).toBe('Đã thu hồi');
    expect(submissionStatusBadgeTone('revoked')).toBe('destructive');
    expect(submissionStatusBadgeTone('revision_requested')).toBe('neutral');

    expect(computeEffectiveSubmissionStatus('revision_requested', 'published')).toBe(
      'revision_requested',
    );
    expect(computeEffectiveSubmissionStatus('revision_requested', 'cancelled')).toBe(
      'event_cancelled',
    );
    expect(computeEffectiveSubmissionStatus('revoked', 'completed')).toBe('revoked');
  });
});
