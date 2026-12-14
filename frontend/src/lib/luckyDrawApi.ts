import { apiFetch, syncEventCheckIns } from './api';
import {
  applyOfflineSyncOutcome,
  getOfflinePackSummary,
  loadOfflineOutbox,
  type OfflinePackSummary,
} from './offlineCheckInStore';
import type { StatusTone } from './statusTone';
import type {
  ForfeitAndRedrawResultView,
  LuckyDrawOverviewView,
  LuckyDrawPrizeView,
  LuckyDrawRoundResultView,
  LuckyDrawWinnerStatus,
  LuckyDrawWinnerView,
} from '../types/api';

export interface CreateLuckyDrawPrizePayload {
  title: string;
  description?: string | null;
  quantity: number;
  display_order?: number;
  exclude_staff?: boolean;
  exclude_speakers?: boolean;
  exclude_prior_event_winners?: boolean;
}

export interface UpdateLuckyDrawPrizePayload {
  title?: string;
  description?: string | null;
  quantity?: number;
  display_order?: number;
  exclude_staff?: boolean;
  exclude_speakers?: boolean;
  exclude_prior_event_winners?: boolean;
}

export interface ExecuteLuckyDrawPayload {
  draw_request_id: string;
  count?: number;
}

export interface ForfeitLuckyDrawWinnerPayload {
  reason?: string | null;
  redraw_immediately?: boolean;
  redraw_request_id?: string | null;
}

export function getLuckyDrawOverview(
  eventId: string,
  signal?: AbortSignal,
): Promise<LuckyDrawOverviewView> {
  return apiFetch<LuckyDrawOverviewView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw`,
    {
      method: 'GET',
      signal,
    },
  );
}

export function createLuckyDrawPrize(
  eventId: string,
  payload: CreateLuckyDrawPrizePayload,
): Promise<LuckyDrawPrizeView> {
  return apiFetch<LuckyDrawPrizeView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/prizes`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function updateLuckyDrawPrize(
  eventId: string,
  prizeId: string,
  payload: UpdateLuckyDrawPrizePayload,
): Promise<LuckyDrawPrizeView> {
  return apiFetch<LuckyDrawPrizeView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/prizes/${encodeURIComponent(prizeId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function archiveLuckyDrawPrize(eventId: string, prizeId: string): Promise<void> {
  return apiFetch<void>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/prizes/${encodeURIComponent(prizeId)}`,
    {
      method: 'DELETE',
      retryOnTransient: false,
    },
  );
}

export function executeLuckyDraw(
  eventId: string,
  prizeId: string,
  payload: ExecuteLuckyDrawPayload,
): Promise<LuckyDrawRoundResultView> {
  return apiFetch<LuckyDrawRoundResultView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/prizes/${encodeURIComponent(prizeId)}/draw`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function claimLuckyDrawWinner(
  eventId: string,
  winnerId: string,
): Promise<LuckyDrawWinnerView> {
  return apiFetch<LuckyDrawWinnerView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/winners/${encodeURIComponent(winnerId)}/claim`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

export function forfeitLuckyDrawWinner(
  eventId: string,
  winnerId: string,
  payload: ForfeitLuckyDrawWinnerPayload,
): Promise<ForfeitAndRedrawResultView> {
  return apiFetch<ForfeitAndRedrawResultView>(
    `/api/v1/admin/events/${encodeURIComponent(eventId)}/lucky-draw/winners/${encodeURIComponent(winnerId)}/forfeit`,
    {
      method: 'POST',
      body: payload,
      retryOnTransient: false,
    },
  );
}

export function winnerStatusLabel(status: LuckyDrawWinnerStatus): string {
  switch (status) {
    case 'won':
      return 'Won';
    case 'claimed':
      return 'Claimed';
    case 'forfeited_absent':
      return 'Absent';
    default:
      return status;
  }
}

export function winnerStatusTone(status: LuckyDrawWinnerStatus): StatusTone {
  switch (status) {
    case 'claimed':
      return 'success';
    case 'won':
      return 'info';
    case 'forfeited_absent':
      return 'warning';
    default:
      return 'neutral';
  }
}

export function formatLuckyDrawTime(iso: string | null | undefined): string {
  if (!iso) return 'None recorded';
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return iso;
  return parsed.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export async function syncLocalOfflineCheckIns(
  eventId: string,
): Promise<{ syncedCount: number; summary: OfflinePackSummary | null }> {
  let outbox = await loadOfflineOutbox(eventId);
  let totalSynced = 0;
  while (outbox.length > 0) {
    const prevLen = outbox.length;
    const batch = outbox.slice(0, 500);
    const report = await syncEventCheckIns(eventId, {
      entries: batch.map((entry) => ({
        ticket_id: entry.ticket_id,
        method: entry.method,
        scanned_at: entry.scanned_at,
      })),
    });
    await applyOfflineSyncOutcome(eventId, batch.length, report);
    totalSynced += batch.length;
    outbox = await loadOfflineOutbox(eventId);
    if (outbox.length >= prevLen) break;
  }
  const summary = await getOfflinePackSummary(eventId);
  return { syncedCount: totalSynced, summary };
}

export function generateDrawRequestId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return '00000000-0000-4000-8000-000000000000';
}
