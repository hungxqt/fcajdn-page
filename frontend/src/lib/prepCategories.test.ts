import { describe, expect, it } from 'vitest';
import {
  PREP_CATEGORIES,
  PREP_CATEGORY_META,
  computeOffsetPreviewIso,
  formatDueStatusLabel,
  formatPrepOffsetLabel,
} from './prepCategories';

describe('prepCategories helpers', () => {
  it('defines all six categories with non-empty metadata', () => {
    expect(PREP_CATEGORIES).toEqual([
      'venue',
      'speakers',
      'av_tech',
      'comms_logistics',
      'event_day',
      'post_event',
    ]);
    for (const cat of PREP_CATEGORIES) {
      expect(PREP_CATEGORY_META[cat].label.length).toBeGreaterThan(0);
      expect(PREP_CATEGORY_META[cat].description.length).toBeGreaterThan(0);
    }
  });

  it('formats relative due offsets cleanly', () => {
    expect(formatPrepOffsetLabel(null)).toBe('No offset');
    expect(formatPrepOffsetLabel(undefined)).toBe('No offset');
    expect(formatPrepOffsetLabel(0)).toBe('Event day (0d)');
    expect(formatPrepOffsetLabel(-14)).toBe('14d before');
    expect(formatPrepOffsetLabel(2)).toBe('+2d after');
  });

  it('computes preview ISO dates from event starts_at and integer day offset', () => {
    const start = '2026-08-20T09:00:00.000Z';
    expect(computeOffsetPreviewIso(start, -7)).toBe('2026-08-13T09:00:00.000Z');
    expect(computeOffsetPreviewIso(start, 0)).toBe('2026-08-20T09:00:00.000Z');
    expect(computeOffsetPreviewIso(start, 2)).toBe('2026-08-22T09:00:00.000Z');
    expect(computeOffsetPreviewIso(start, null)).toBeNull();
    expect(computeOffsetPreviewIso('invalid-date', -1)).toBeNull();
  });

  it('computes overdue and upcoming status labels while ignoring done/skipped tasks', () => {
    const now = Date.parse('2026-08-10T12:00:00.000Z');

    expect(formatDueStatusLabel('2026-08-08T10:00:00.000Z', 'todo', now)).toEqual({
      label: 'Overdue 2d',
      isOverdue: true,
    });
    expect(formatDueStatusLabel('2026-08-10T09:00:00.000Z', 'in_progress', now)).toEqual({
      label: 'Overdue 3h',
      isOverdue: true,
    });
    expect(formatDueStatusLabel('2026-08-10T11:30:00.000Z', 'todo', now)).toEqual({
      label: 'Overdue',
      isOverdue: true,
    });
    expect(formatDueStatusLabel('2026-08-13T12:00:00.000Z', 'todo', now)).toEqual({
      label: 'Due in 3d',
      isOverdue: false,
    });
    expect(formatDueStatusLabel('2026-08-10T18:00:00.000Z', 'todo', now)).toEqual({
      label: 'Due today',
      isOverdue: false,
    });

    expect(formatDueStatusLabel('2026-08-01T10:00:00.000Z', 'done', now)).toBeNull();
    expect(formatDueStatusLabel('2026-08-01T10:00:00.000Z', 'skipped', now)).toBeNull();
    expect(formatDueStatusLabel(null, 'todo', now)).toBeNull();
    expect(formatDueStatusLabel('bad-date', 'todo', now)).toBeNull();
  });
});
