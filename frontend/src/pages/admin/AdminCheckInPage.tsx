import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw, Search } from 'lucide-react';
import { Badge } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import {
  CheckInResult,
  type CheckInSubmissionOutcome,
} from '../../components/check-in/CheckInResult';
import { QrScannerPanel } from '../../components/check-in/QrScannerPanel';
import { apiFetch } from '../../lib/api';
import {
  getCheckInErrorMessage,
  getFriendlyErrorMessage,
  isUncertainCheckInError,
} from '../../lib/errors';
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatEventDateTime,
} from '../../lib/format';
import {
  computeCheckInWindowBounds,
  formatTicketId,
  normalizeTicketIdInput,
  participationRoleLabel,
} from '../../lib/tickets';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import { translate } from '../../i18n/localeStore';
import type { Locale } from '../../i18n/types';
import type {
  AdminEventSummaryView,
  CheckInCredential,
  CheckInHistoryResponse,
  CheckInResponse,
  EventStatus,
  EventSummaryView,
  EventView,
  ListResponse,
  ViewerParticipationType,
} from '../../types/api';
import '../../components/check-in/check-in.css';

function describeEventAdmissionAvailability(
  event: EventSummaryView,
  locale: Locale,
): {
  hardBlocked: boolean;
  notice: string | null;
} {
  if (event.status === 'draft') {
    return {
      hardBlocked: true,
      notice: translate(locale, 'checkIn.page.availability.draft'),
    };
  }
  if (event.status === 'cancelled') {
    return {
      hardBlocked: true,
      notice: translate(locale, 'checkIn.page.availability.cancelled'),
    };
  }
  if (event.status === 'completed') {
    return {
      hardBlocked: true,
      notice: translate(locale, 'checkIn.page.availability.completed'),
    };
  }

  const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
  const nowMs = Date.now();
  if (opensAtIso && nowMs < new Date(opensAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice: translate(locale, 'checkIn.page.availability.beforeWindow', {
        time: formatEventDateTime(opensAtIso, locale),
      }),
    };
  }
  if (closesAtIso && nowMs >= new Date(closesAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice: translate(locale, 'checkIn.page.availability.afterWindow', {
        time: formatEventDateTime(closesAtIso, locale),
      }),
    };
  }
  return { hardBlocked: false, notice: null };
}

export function AdminCheckInPage() {
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminCheckIn'));
  const [searchParams, setSearchParams] = useSearchParams();
  const selectedEventId = searchParams.get('event_id')?.trim() || '';

  // Event chooser state
  const [chooserOpen, setChooserOpen] = useState<boolean>(() => !selectedEventId);
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<EventStatus | 'all'>('all');
  const [eventsPage, setEventsPage] = useState(1);
  const [eventsResult, setEventsResult] = useState<ListResponse<AdminEventSummaryView> | null>(null);
  const [eventsLoading, setEventsLoading] = useState(true);
  const [eventsError, setEventsError] = useState<string | null>(null);

  // Selected event details
  const [selectedEvent, setSelectedEvent] = useState<EventSummaryView | null>(null);
  const [selectedEventLoading, setSelectedEventLoading] = useState(false);
  const [selectedEventError, setSelectedEventError] = useState<string | null>(null);

  // Manual ticket input & submission state
  const [manualInput, setManualInput] = useState('');
  const [manualFieldError, setManualFieldError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [outcomesByEvent, setOutcomesByEvent] = useState<
    Record<string, CheckInSubmissionOutcome>
  >({});

  // History state for currently selected event
  const [historyRoleFilter, setHistoryRoleFilter] = useState<'all' | ViewerParticipationType>(
    'all',
  );
  const [historyPage, setHistoryPage] = useState(1);
  const [history, setHistory] = useState<CheckInHistoryResponse | null>(null);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const inFlightRef = useRef(false);
  const mountedRef = useRef(true);
  const selectedEventIdRef = useRef(selectedEventId);
  selectedEventIdRef.current = selectedEventId;

  const manualInputRef = useRef<HTMLInputElement | null>(null);
  const historyAbortRef = useRef<AbortController | null>(null);
  const historyReqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      historyAbortRef.current?.abort();
    };
  }, []);

  // Debounce event search
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      setDebouncedQuery(trimmed.length >= 2 ? trimmed : '');
      setEventsPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  // Load admin event list
  useEffect(() => {
    const controller = new AbortController();
    setEventsLoading(true);
    setEventsError(null);

    apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
      query: {
        status: statusFilter === 'all' ? undefined : statusFilter,
        sort: '-starts_at',
        q: debouncedQuery || undefined,
        page: eventsPage,
        page_size: 20,
      },
      signal: controller.signal,
    })
      .then((res) => {
        if (controller.signal.aborted) return;
        setEventsResult(res);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setEventsError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setEventsLoading(false);
        }
      });

    return () => controller.abort();
  }, [debouncedQuery, eventsPage, statusFilter]);

  // Load selected event details (cancels stale read on event change)
  useEffect(() => {
    if (!selectedEventId) {
      setSelectedEvent(null);
      setSelectedEventError(null);
      setSelectedEventLoading(false);
      setChooserOpen(true);
      return undefined;
    }

    const fromList = eventsResult?.data.find((ev) => ev.id === selectedEventId) ?? null;
    if (fromList) {
      setSelectedEvent(fromList);
    }

    const controller = new AbortController();
    setSelectedEventLoading(!fromList);
    setSelectedEventError(null);

    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(selectedEventId)}`, {
      signal: controller.signal,
    })
      .then((ev) => {
        if (controller.signal.aborted || selectedEventIdRef.current !== selectedEventId) return;
        setSelectedEvent(ev);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (controller.signal.aborted || selectedEventIdRef.current !== selectedEventId) return;
        if (!fromList) {
          setSelectedEvent(null);
          setSelectedEventError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted && selectedEventIdRef.current === selectedEventId) {
          setSelectedEventLoading(false);
        }
      });

    return () => controller.abort();
  }, [eventsResult, selectedEventId]);

  const fetchHistory = useCallback(
    async (targetEventId: string, pageArg: number, roleArg: 'all' | ViewerParticipationType) => {
      if (!targetEventId) {
        historyAbortRef.current?.abort();
        historyAbortRef.current = null;
        setHistory(null);
        setHistoryError(null);
        setHistoryLoading(false);
        return;
      }

      historyAbortRef.current?.abort();
      const controller = new AbortController();
      historyAbortRef.current = controller;
      const seq = ++historyReqSeqRef.current;

      setHistoryLoading(true);
      setHistoryError(null);

      try {
        const res = await apiFetch<CheckInHistoryResponse>(
          `/api/v1/admin/events/${encodeURIComponent(targetEventId)}/check-ins`,
          {
            query: {
              page: pageArg,
              page_size: 20,
              type: roleArg === 'all' ? undefined : roleArg,
            },
            signal: controller.signal,
          },
        );
        if (
          controller.signal.aborted ||
          seq !== historyReqSeqRef.current ||
          selectedEventIdRef.current !== targetEventId
        ) {
          return;
        }
        setHistory(res);
      } catch (err) {
        if (
          (err instanceof DOMException && err.name === 'AbortError') ||
          controller.signal.aborted ||
          seq !== historyReqSeqRef.current ||
          selectedEventIdRef.current !== targetEventId
        ) {
          return;
        }
        setHistoryError(getFriendlyErrorMessage(err));
      } finally {
        if (activeSameController(historyAbortRef.current, controller)) {
          historyAbortRef.current = null;
        }
        if (seq === historyReqSeqRef.current && selectedEventIdRef.current === targetEventId) {
          setHistoryLoading(false);
        }
      }
    },
    [],
  );

  // Reset per-event view filters and reload history when selected event changes
  useEffect(() => {
    setManualFieldError(null);
    setHistory(null);
    setHistoryError(null);
    if (!selectedEventId) {
      return undefined;
    }
    void fetchHistory(selectedEventId, historyPage, historyRoleFilter);
    return () => {
      historyAbortRef.current?.abort();
    };
  }, [fetchHistory, historyPage, historyRoleFilter, selectedEventId]);

  const handleSelectEvent = (eventId: string) => {
    setHistoryPage(1);
    setHistoryRoleFilter('all');
    setManualFieldError(null);
    setChooserOpen(false);
    const next = new URLSearchParams();
    next.set('event_id', eventId);
    setSearchParams(next);
  };

  /**
   * Shared transactional admission caller for manual ID (Task 5) and QR scanner (Task 6).
   * Captures `eventId` at submission time, enforces a synchronous in-flight guard, never cancels
   * the server write when switching events, and binds the outcome exclusively to `eventId`.
   */
  const submitCredential = useCallback(
    async (
      eventId: string,
      credential:
        | { method: 'qr'; qr_payload: string }
        | { method: 'manual'; ticket_id: string },
    ): Promise<void> => {
      if (!eventId || inFlightRef.current) {
        return;
      }
      inFlightRef.current = true;
      setSubmitting(true);
      setManualFieldError(null);

      try {
        const result = await apiFetch<CheckInResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins`,
          {
            method: 'POST',
            body: credential,
            retryOnTransient: false,
          },
        );
        if (!mountedRef.current) return;

        setOutcomesByEvent((prev) => ({
          ...prev,
          [eventId]: { kind: 'response', response: result, credential },
        }));

        if (selectedEventIdRef.current === eventId) {
          if (credential.method === 'manual') {
            setManualInput('');
            manualInputRef.current?.focus();
          }
          void fetchHistory(eventId, historyPage, historyRoleFilter);
        }
      } catch (err) {
        if (!mountedRef.current) return;

        if (isUncertainCheckInError(err)) {
          setOutcomesByEvent((prev) => ({
            ...prev,
            [eventId]: {
              kind: 'uncertain',
              message: getCheckInErrorMessage(err),
              credential,
            },
          }));
        } else {
          setOutcomesByEvent((prev) => ({
            ...prev,
            [eventId]: {
              kind: 'error',
              message: getCheckInErrorMessage(err),
              credential,
            },
          }));
        }
      } finally {
        inFlightRef.current = false;
        if (mountedRef.current) {
          setSubmitting(false);
        }
      }
    },
    [fetchHistory, historyPage, historyRoleFilter],
  );

  const handleManualSubmit = (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (!selectedEventId || inFlightRef.current) return;

    const normalized = normalizeTicketIdInput(manualInput);
    if (!normalized) {
      setManualFieldError(t('checkIn.page.invalidTicketFormat'));
      manualInputRef.current?.focus();
      return;
    }

    setManualFieldError(null);
    void submitCredential(selectedEventId, {
      method: 'manual',
      ticket_id: normalized,
    });
  };

  const availability = selectedEvent
    ? describeEventAdmissionAvailability(selectedEvent, locale)
    : { hardBlocked: true, notice: null };
  const windowBounds = selectedEvent
    ? computeCheckInWindowBounds(selectedEvent.starts_at, selectedEvent.ends_at)
    : { opensAtIso: null, closesAtIso: null };
  const currentOutcome = selectedEventId ? (outcomesByEvent[selectedEventId] ?? null) : null;

  const describedByIds = [
    'manual-ticket-id-hint',
    manualFieldError ? 'manual-ticket-id-error' : null,
  ]
    .filter(Boolean)
    .join(' ');

  return (
    <div className="checkin-page">
      <div className="checkin-header">
        <h1 className="page-title">{t('checkIn.page.heading')}</h1>
        <p className="page-subtitle">{t('checkIn.page.subtitleExact')}</p>
      </div>

      {/* 1. Event Chooser */}
      <section className="checkin-card" aria-labelledby="checkin-event-chooser-heading">
        <div className="checkin-section-header">
          <h2 id="checkin-event-chooser-heading" className="checkin-section-title">
            {t('checkIn.page.step1Title')}
          </h2>
          {selectedEvent ? (
            <Button
              variant="secondary"
              className="checkin-btn-compact"
              onClick={() => setChooserOpen((prev) => !prev)}
            >
              {chooserOpen ? t('checkIn.page.collapseListBtn') : t('checkIn.page.changeEventBtn')}
            </Button>
          ) : null}
        </div>

        {chooserOpen ? (
          <>
            <div className="checkin-chooser-filters">
              <div className="checkin-search-wrap">
                <Search size={16} className="checkin-search-icon" aria-hidden="true" />
                <input
                  type="search"
                  aria-label={t('checkIn.page.eventSearchAria')}
                  className="input checkin-control checkin-search-input"
                  placeholder={t('checkIn.page.eventSearchPlaceholder')}
                  value={searchInput}
                  onChange={(e) => setSearchInput(e.target.value)}
                />
              </div>

              <select
                aria-label={t('checkIn.page.eventStatusAria')}
                className="select checkin-control"
                value={statusFilter}
                onChange={(e) => {
                  setStatusFilter(e.target.value as EventStatus | 'all');
                  setEventsPage(1);
                }}
              >
                <option value="all">{t('checkIn.page.statusAll')}</option>
                <option value="published">{t('checkIn.page.statusPublished')}</option>
                <option value="completed">{t('checkIn.page.statusCompleted')}</option>
                <option value="cancelled">{t('checkIn.page.statusCancelled')}</option>
                <option value="draft">{t('checkIn.page.statusDraft')}</option>
              </select>
            </div>

            {eventsError ? (
              <div className="checkin-notice checkin-notice-error" role="alert">
                <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{eventsError}</div>
              </div>
            ) : null}

            {eventsLoading && !eventsResult ? (
              <LoadingState label={t('checkIn.page.loadingEvents')} />
            ) : !eventsResult || eventsResult.data.length === 0 ? (
              <EmptyState
                title={t('checkIn.page.emptyFilteredEventsTitle')}
                description={t('checkIn.page.emptyFilteredEventsDesc')}
              />
            ) : (
              <>
                <div className="checkin-event-list">
                  {eventsResult.data.map((ev) => {
                    const isSelected = ev.id === selectedEventId;
                    return (
                      <button
                        key={ev.id}
                        type="button"
                        aria-label={t('checkIn.page.selectEventAria', { title: ev.title })}
                        aria-pressed={isSelected}
                        className={`checkin-event-option ${isSelected ? 'selected' : ''}`}
                        onClick={() => handleSelectEvent(ev.id)}
                      >
                        <div className="checkin-event-option-info">
                          <span className="checkin-event-option-title">{ev.title}</span>
                          <span className="checkin-event-option-meta tabular-nums">
                            {formatDateRange(ev.starts_at, ev.ends_at, locale)}
                          </span>
                        </div>
                        <Badge tone={eventStatusBadgeTone(ev.status)}>
                          {eventStatusLabel(ev.status, locale)}
                        </Badge>
                      </button>
                    );
                  })}
                </div>
                <Pagination meta={eventsResult.meta} onPageChange={setEventsPage} />
              </>
            )}
          </>
        ) : null}
      </section>

      {/* Selected Event Banner + Controls + Result + History */}
      {selectedEventLoading && !selectedEvent ? (
        <LoadingState label={t('checkIn.page.loadingSelectedEvent')} />
      ) : selectedEventError && !selectedEvent ? (
        <div className="checkin-notice checkin-notice-error" role="alert">
          <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
          <div className="checkin-notice-body">{selectedEventError}</div>
        </div>
      ) : selectedEvent ? (
        <>
          <section className="checkin-selected-banner" aria-labelledby="checkin-selected-event-heading">
            <div className="checkin-selected-top">
              <div className="checkin-selected-badges">
                <Badge tone={eventStatusBadgeTone(selectedEvent.status)}>
                  {eventStatusLabel(selectedEvent.status, locale)}
                </Badge>
              </div>
              <Link
                to={`/admin/events/${encodeURIComponent(selectedEvent.id)}`}
                className="ticket-back-link"
              >
                {t('checkIn.page.eventDetailLink')}
              </Link>
            </div>

            <h2 id="checkin-selected-event-heading" className="checkin-selected-title">
              {selectedEvent.title}
            </h2>

            <div className="checkin-window-grid">
              <div className="checkin-window-item">
                <span className="checkin-window-label">{t('checkIn.page.eventTimeLabel')}</span>
                <span className="checkin-window-value tabular-nums">
                  {formatDateRange(selectedEvent.starts_at, selectedEvent.ends_at, locale)}
                </span>
              </div>
              <div className="checkin-window-item">
                <span className="checkin-window-label">{t('checkIn.page.checkInWindowLabel')}</span>
                <span className="checkin-window-value tabular-nums">
                  {windowBounds.opensAtIso && windowBounds.closesAtIso
                    ? `${formatEventDateTime(windowBounds.opensAtIso, locale)} – ${formatEventDateTime(windowBounds.closesAtIso, locale)}`
                    : '—'}
                </span>
              </div>
            </div>

            {availability.notice ? (
              <div
                className={`checkin-notice ${availability.hardBlocked ? 'checkin-notice-error' : 'checkin-notice-warning'}`}
                role="note"
              >
                <Info size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{availability.notice}</div>
              </div>
            ) : null}
          </section>

          {/* Camera QR Scanner */}
          <section className="checkin-card" aria-labelledby="checkin-scanner-heading">
            <h2 id="checkin-scanner-heading" className="checkin-section-title">
              {t('checkIn.page.step2Title')}
            </h2>
            <QrScannerPanel
              key={selectedEvent.id}
              enabled={!availability.hardBlocked}
              onDecoded={(qrPayload) => {
                void submitCredential(selectedEvent.id, {
                  method: 'qr',
                  qr_payload: qrPayload,
                });
              }}
            />
          </section>

          {/* Manual ID Check-in Form */}
          <section className="checkin-card" aria-labelledby="checkin-manual-heading">
            <h2 id="checkin-manual-heading" className="checkin-section-title">
              {t('checkIn.page.step3Title')}
            </h2>

            <form className="checkin-manual-form" onSubmit={handleManualSubmit} noValidate>
              <div className="field">
                <label className="field-label" htmlFor="manual-ticket-id">
                  {t('checkIn.page.ticketIdLabel')}
                </label>
                <div className="checkin-manual-row">
                  <input
                    ref={manualInputRef}
                    id="manual-ticket-id"
                    type="text"
                    className={`input checkin-code-input ${manualFieldError ? 'input-error' : ''}`}
                    placeholder="7A2F-9C10-BD63-E084-52AC"
                    maxLength={64}
                    autoComplete="off"
                    autoCorrect="off"
                    autoCapitalize="characters"
                    spellCheck={false}
                    disabled={availability.hardBlocked}
                    aria-invalid={Boolean(manualFieldError) || undefined}
                    aria-describedby={describedByIds || undefined}
                    value={manualInput}
                    onChange={(e) => {
                      setManualInput(e.target.value);
                      if (manualFieldError) setManualFieldError(null);
                    }}
                  />
                  <Button
                    type="submit"
                    variant="primary"
                    className="checkin-btn"
                    loading={submitting}
                    disabled={availability.hardBlocked}
                  >
                    {t('checkIn.page.checkInBtn')}
                  </Button>
                </div>
                <span id="manual-ticket-id-hint" className="field-hint">
                  {t('checkIn.page.ticketHint')}
                </span>
                {manualFieldError ? (
                  <span id="manual-ticket-id-error" className="field-error" role="alert">
                    {manualFieldError}
                  </span>
                ) : null}
              </div>
            </form>
          </section>

          {/* Check-in Result */}
          <CheckInResult
            outcome={currentOutcome}
            submitting={submitting}
            onRetry={(credential: CheckInCredential) => {
              void submitCredential(selectedEvent.id, credential);
            }}
          />

          {/* Recent Attendance History */}
          <section className="checkin-card" aria-labelledby="checkin-history-heading">
            <div className="checkin-section-header">
              <h2 id="checkin-history-heading" className="checkin-section-title">
                {t('checkIn.page.historyHeading')}
              </h2>
              <Button
                variant="outline"
                className="checkin-btn-compact"
                loading={historyLoading}
                onClick={() => void fetchHistory(selectedEvent.id, historyPage, historyRoleFilter)}
              >
                <RefreshCw size={15} aria-hidden="true" />
                <span>{t('checkIn.page.refreshBtn')}</span>
              </Button>
            </div>

            <div className="checkin-summary-grid">
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">{t('checkIn.page.statsTotal')}</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_total ?? 0}
                </span>
              </div>
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">{t('checkIn.page.statsAttendees')}</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_attendees ?? 0}
                </span>
              </div>
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">{t('checkIn.page.statsSpeakers')}</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_speakers ?? 0}
                </span>
              </div>
            </div>

            <div className="checkin-history-toolbar">
              <select
                aria-label={t('checkIn.page.roleFilterAria')}
                className="select checkin-control checkin-role-select"
                value={historyRoleFilter}
                onChange={(e) => {
                  setHistoryRoleFilter(e.target.value as 'all' | ViewerParticipationType);
                  setHistoryPage(1);
                }}
              >
                <option value="all">{t('checkIn.page.roleAll')}</option>
                <option value="attendee">{t('checkIn.page.roleAttendee')}</option>
                <option value="speaker">{t('checkIn.page.roleSpeaker')}</option>
              </select>
            </div>

            {historyError ? (
              <div className="checkin-notice checkin-notice-error" role="alert">
                <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{historyError}</div>
              </div>
            ) : null}

            {historyLoading && !history ? (
              <LoadingState label={t('checkIn.page.loadingHistory')} />
            ) : !history || history.data.length === 0 ? (
              <EmptyState
                title={t('checkIn.page.historyEmptyTitle')}
                description={t('checkIn.page.historyEmptyDesc')}
              />
            ) : (
              <>
                <div className="checkin-history-list">
                  {history.data.map((item) => (
                    <div key={item.id} className="checkin-history-row">
                      <div className="checkin-history-main">
                        <div className="checkin-history-person">
                          <span className="checkin-history-name">{item.participant.name}</span>
                          <Badge tone="neutral">
                            {participationRoleLabel(item.participant.type, locale)}
                          </Badge>
                        </div>
                        <div className="checkin-history-sub">
                          {t('checkIn.page.ticketCodePrefix')}{' '}
                          <code className="checkin-result-code">
                            {formatTicketId(item.ticket_id)}
                          </code>
                        </div>
                      </div>
                      <div className="checkin-history-right tabular-nums">
                        <span>{formatEventDateTime(item.checked_in_at, locale)}</span>
                        <span>
                          {item.method === 'qr'
                            ? t('checkIn.page.methodQr')
                            : t('checkIn.page.methodCode')}{' '}
                          · {item.checked_in_by.name}
                        </span>
                      </div>
                    </div>
                  ))}
                </div>
                <Pagination meta={history.meta} onPageChange={setHistoryPage} />
              </>
            )}
          </section>
        </>
      ) : null}
    </div>
  );
}

function activeSameController(
  current: AbortController | null,
  target: AbortController,
): boolean {
  return current === target;
}
