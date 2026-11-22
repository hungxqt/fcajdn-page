import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { BatchReviewModal } from '../components/admin/BatchReviewModal';
import { LocaleSwitcher } from '../components/layout/LocaleSwitcher';
import { ApiError } from '../lib/api';
import {
  extractFieldErrors,
  getCheckInErrorMessage,
  getFriendlyErrorMessage,
} from '../lib/errors';
import {
  buildDefaultCloneTitle,
  eventStatusLabel,
  formatCheckInRosterStatus,
  formatDateRange,
  formatDurationLabel,
  formatEventDateTime,
  formatPendingAge,
} from '../lib/format';
import { ticketBlockedReasonLabel } from '../lib/tickets';
import {
  formatDocumentTitle,
  resetDocumentTitleTrackerForTest,
  useDocumentTitle,
} from '../lib/useDocumentTitle';
import { validateEmail, validatePassword } from '../lib/validation';
import { I18nProvider, useI18n } from './I18nContext';
import { LOCALE_STORAGE_KEY, getCurrentLocale, setCurrentLocale } from './localeStore';
import { en } from './en';
import { vi } from './vi';

function flattenMessages(
  obj: Record<string, unknown>,
  prefix = '',
): Array<[string, string]> {
  const entries: Array<[string, string]> = [];
  for (const [k, v] of Object.entries(obj)) {
    const path = prefix ? `${prefix}.${k}` : k;
    if (typeof v === 'string') {
      entries.push([path, v]);
    } else if (v && typeof v === 'object') {
      entries.push(...flattenMessages(v as Record<string, unknown>, path));
    }
  }
  return entries;
}

function extractPlaceholders(template: string): string[] {
  const matches = template.match(/\{[a-zA-Z0-9_]+\}/g) ?? [];
  return [...matches].sort();
}

function I18nProbe({ titleKey }: { titleKey: 'eventsDiscovery' | 'account' }) {
  const { locale, t } = useI18n();
  useDocumentTitle(t(`routes.${titleKey}`));
  return (
    <div>
      <span data-testid="locale-value">{locale}</span>
      <span data-testid="nav-events">{t('nav.events')}</span>
      <LocaleSwitcher variant="drawer" />
    </div>
  );
}

describe('Typed Bilingual VI / EN i18n Core & Non-React Helpers (Task 2)', () => {
  beforeEach(() => {
    window.localStorage.clear();
    setCurrentLocale('vi');
    resetDocumentTitleTrackerForTest();
  });

  afterEach(() => {
    window.localStorage.clear();
    setCurrentLocale('vi');
    resetDocumentTitleTrackerForTest();
  });

  it('guarantees strict leaf keyset and {placeholder} parity between vi and en dictionaries', () => {
    const viEntries = flattenMessages(vi as unknown as Record<string, unknown>);
    const enEntries = flattenMessages(en as unknown as Record<string, unknown>);

    const viMap = new Map(viEntries);
    const enMap = new Map(enEntries);

    expect([...viMap.keys()].sort()).toEqual([...enMap.keys()].sort());
    for (const [key, viVal] of viMap.entries()) {
      const enVal = enMap.get(key)!;
      expect(viVal.trim().length, `Empty vi string at ${key}`).toBeGreaterThan(0);
      expect(enVal.trim().length, `Empty en string at ${key}`).toBeGreaterThan(0);
      expect(extractPlaceholders(enVal), `Placeholder mismatch at ${key}`).toEqual(
        extractPlaceholders(viVal),
      );
    }
  });

  it('defaults to vi, updates <html lang> and localStorage, and switches live React + document.title', () => {
    expect(getCurrentLocale()).toBe('vi');
    expect(document.documentElement.getAttribute('lang')).toBe('vi');

    render(
      <I18nProvider>
        <I18nProbe titleKey="account" />
      </I18nProvider>,
    );

    expect(screen.getByTestId('locale-value').textContent).toBe('vi');
    expect(screen.getByTestId('nav-events').textContent).toBe('Sự kiện');
    expect(document.title).toBe('Tài khoản của tôi — FCAJ Sharing');

    fireEvent.click(screen.getByRole('button', { name: 'English' }));

    expect(screen.getByTestId('locale-value').textContent).toBe('en');
    expect(screen.getByTestId('nav-events').textContent).toBe('Events');
    expect(document.documentElement.getAttribute('lang')).toBe('en');
    expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('en');
    expect(document.title).toBe('My account — FCAJ Sharing');

    fireEvent.click(screen.getByRole('button', { name: 'Tiếng Việt' }));
    expect(document.documentElement.getAttribute('lang')).toBe('vi');
    expect(screen.getByTestId('nav-events').textContent).toBe('Sự kiện');
    expect(document.title).toBe('Tài khoản của tôi — FCAJ Sharing');
  });

  it('preserves Asia/Ho_Chi_Minh 24h DD/MM/YYYY HH:mm while localizing formatters and titles in EN', () => {
    setCurrentLocale('en');

    expect(formatEventDateTime('2026-12-20T02:00:00Z')).toBe('20/12/2026, 09:00');
    expect(formatDateRange('2026-12-20T02:00:00Z', '2026-12-20T04:00:00Z')).toBe(
      '20/12/2026, 09:00 – 11:00',
    );
    expect(formatDurationLabel('2026-12-01T02:00:00Z', '2026-12-01T04:30:00Z')).toBe(
      '2 hr 30 min',
    );
    expect(formatPendingAge(52 * 3600)).toBe('2 d 4 hr');
    expect(formatCheckInRosterStatus('2026-11-10T12:15:00Z', 'qr')).toBe(
      'Checked in (19:15 10/11 · QR)',
    );
    expect(eventStatusLabel('published')).toBe('Published');
    expect(buildDefaultCloneTitle('Rust Workshop')).toBe('Rust Workshop (Copy)');
    expect(ticketBlockedReasonLabel('event_cancelled')).toMatch(/cancelled/i);
    expect(formatDocumentTitle(null)).toBe('FCAJ Sharing — Technical Sharing Community');
  });

  it('translates structured ApiError and client validation messages cleanly in both vi and en', () => {
    const rateErr = new ApiError({
      status: 429,
      code: 'rate_limited',
      description: 'Slow down',
      retryAfterSeconds: 15,
    });
    const fieldErr = new ApiError({
      status: 422,
      code: 'validation_failed',
      description: 'Validation failed',
      errors: {
        email: [{ code: 'required', message: 'Email là bắt buộc.' }],
      },
    });
    const networkErr = new ApiError({ status: 0, code: 'network_error', description: '' });

    setCurrentLocale('vi');
    expect(validateEmail('')).toBe('Vui lòng nhập email.');
    expect(validatePassword('short')).toBe('Mật khẩu cần tối thiểu 12 ký tự.');
    expect(getFriendlyErrorMessage(rateErr)).toContain('15 giây');
    expect(extractFieldErrors(fieldErr).email).toBe('Email là bắt buộc.');

    setCurrentLocale('en');
    expect(validateEmail('')).toBe('Please enter an email address.');
    expect(validatePassword('short')).toBe('Password must be at least 12 characters.');
    expect(getFriendlyErrorMessage(rateErr)).toBe('Too many requests. Please wait 15 seconds.');
    expect(getFriendlyErrorMessage(fieldErr)).toBe('This field is required.');
    expect(extractFieldErrors(fieldErr).email).toBe('This field is required.');
    expect(getCheckInErrorMessage(networkErr)).toBe(
      'Outcome unconfirmed. Retry with the same ticket.',
    );
  });

  it('re-renders Wave 2 BatchReviewModal headings, capacity split, and validation dynamically on VI <-> EN toggle', () => {
    render(
      <I18nProvider>
        <LocaleSwitcher variant="drawer" />
        <BatchReviewModal
          open
          decision="reject"
          eventId="ev-1"
          eventTitle="Rust Async Meetup"
          registrationIds={['r1', 'r2', 'r3']}
          generalSelectedCount={2}
          extraSlotSelectedCount={1}
          capacity={50}
          generalRegisteredCount={40}
          onClose={() => {}}
          onSuccess={() => {}}
        />
      </I18nProvider>,
    );

    expect(screen.getByRole('button', { name: /Xác nhận từ chối 3/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'English' }));

    expect(
      screen.getByRole('heading', { name: 'Batch Reject (3 applications)' }),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm Reject 3' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Reject 3' }));
    expect(
      screen.getByText('Please enter a shared rejection reason (1 to 1000 characters).'),
    ).toBeInTheDocument();
  });
});
