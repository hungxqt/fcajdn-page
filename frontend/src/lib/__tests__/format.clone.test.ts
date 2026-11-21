import { describe, expect, it } from 'vitest';
import {
  buildDefaultCloneTitle,
  computeEffectiveSubmissionStatus,
  formatDurationLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  suggestClonedStartsAt,
} from '../format';

describe('format — Wave 2 cloning and speaker proposal status helpers', () => {
  it('builds a default copy title within 200 Unicode characters', () => {
    expect(buildDefaultCloneTitle('Rust and AI workshop')).toBe('Rust and AI workshop (Copy)');
    const longTitle = 'Special cloud event in Da Nang '.repeat(8);
    const cloned = buildDefaultCloneTitle(longTitle);
    expect(cloned.endsWith(' (Copy)')).toBe(true);
    expect(Array.from(cloned).length).toBeLessThanOrEqual(200);
    expect(cloned.length).toBeLessThanOrEqual(200);
  });

  it('falls back cleanly when source title is empty or control-only', () => {
    expect(buildDefaultCloneTitle('   \t\n  ')).toBe('Event copy');
  });

  it('suggests a future datetime-local preserving weekday and wall-clock time', () => {
    const sourceStartsAt = '2026-11-10T02:30:00Z';
    const nowMs = Date.parse('2026-11-18T03:00:00Z');
    expect(suggestClonedStartsAt(sourceStartsAt, 'Asia/Ho_Chi_Minh', nowMs))
      .toBe('2026-11-24T09:30');
  });

  it('formats event duration labels in English', () => {
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T04:00:00Z')).toBe('2 hr');
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T04:30:00Z')).toBe('2 hr 30 min');
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T02:45:00Z')).toBe('45 min');
  });

  it('maps changes-requested and revoked proposal statuses accurately', () => {
    expect(submissionStatusLabel('revision_requested')).toBe('Changes requested');
    expect(submissionStatusLabel('revoked')).toBe('Revoked');
    expect(submissionStatusBadgeTone('revoked')).toBe('destructive');
    expect(submissionStatusBadgeTone('revision_requested')).toBe('neutral');
    expect(computeEffectiveSubmissionStatus('revision_requested', 'published')).toBe('revision_requested');
    expect(computeEffectiveSubmissionStatus('revision_requested', 'cancelled')).toBe('event_cancelled');
    expect(computeEffectiveSubmissionStatus('revoked', 'completed')).toBe('revoked');
  });
});
