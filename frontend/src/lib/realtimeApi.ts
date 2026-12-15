import { apiFetch } from './api';
import type { AdminRealtimeSettingsView } from '../types/generated/AdminRealtimeSettingsView';
import type { AdminRealtimeModuleFlagView } from '../types/generated/AdminRealtimeModuleFlagView';
import type { AdminRealtimeAuditEntryView } from '../types/generated/AdminRealtimeAuditEntryView';
import type { PublicRealtimeConfigView } from '../types/generated/PublicRealtimeConfigView';
import type { RealtimeFlagAuditChangeView } from '../types/generated/RealtimeFlagAuditChangeView';

export type {
  AdminRealtimeAuditEntryView,
  AdminRealtimeModuleFlagView,
  AdminRealtimeSettingsView,
  PublicRealtimeConfigView,
  RealtimeFlagAuditChangeView,
};

export const REALTIME_MODULE_KEYS = [
  'realtime.public_events',
  'realtime.event_details',
  'realtime.attendee_registration',
  'realtime.checkin',
  'realtime.speaker_proposals',
  'realtime.review_queue',
  'realtime.live_qa',
  'realtime.volunteers',
  'realtime.announcements',
  'realtime.community',
  'realtime.event_resources',
  'realtime.admin_dashboard',
  'realtime.analytics',
  'realtime.audit_logs',
] as const;

export type RealtimeModuleKey = (typeof REALTIME_MODULE_KEYS)[number];

export interface RealtimeWireEvent {
  event_id: string;
  topic: string;
  module: string;
  version: number;
  timestamp: string;
}

export interface RealtimeResyncEvent {
  reason: 'replay_gap' | 'lagged' | 'reconnected' | 'module_enabled' | string;
  latest_version?: number;
  skipped?: number;
}

export interface AdminRealtimeSettingsPatchPayload {
  enabled?: boolean;
  modules?: Record<string, boolean>;
}

export const DISABLED_REALTIME_CONFIG: PublicRealtimeConfigView = {
  enabled: false,
  modules: {},
  version: 0,
};

export function getPublicRealtimeConfig(
  signal?: AbortSignal,
): Promise<PublicRealtimeConfigView> {
  return apiFetch<PublicRealtimeConfigView>('/api/v1/config/realtime', {
    method: 'GET',
    signal,
  });
}

export function getAdminRealtimeSettings(
  signal?: AbortSignal,
): Promise<AdminRealtimeSettingsView> {
  return apiFetch<AdminRealtimeSettingsView>('/api/v1/admin/settings/realtime', {
    method: 'GET',
    signal,
  });
}

export function patchAdminRealtimeSettings(
  payload: AdminRealtimeSettingsPatchPayload,
): Promise<AdminRealtimeSettingsView> {
  return apiFetch<AdminRealtimeSettingsView>('/api/v1/admin/settings/realtime', {
    method: 'PATCH',
    body: payload,
  });
}
