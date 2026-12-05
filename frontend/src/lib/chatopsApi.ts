import { apiFetch } from './api';
import type { StatusTone } from './statusTone';
import type {
  ChatopsDeliveryListResponse,
  ChatopsDeliveryStatus,
  ChatopsEndpointListResponse,
  ChatopsEndpointView,
  ChatopsProvider,
  ChatopsTestPingResponse,
  ChatopsTriggerType,
  CreateChatopsEndpointRequest,
  ListChatopsDeliveriesParams,
  ListChatopsEndpointsParams,
  UpdateChatopsEndpointRequest,
} from '../types/api';

/**
 * List ChatOps webhook endpoints configured by platform admins.
 */
export function listChatopsEndpoints(
  params: ListChatopsEndpointsParams = {},
  signal?: AbortSignal,
): Promise<ChatopsEndpointListResponse> {
  return apiFetch<ChatopsEndpointListResponse>('/api/v1/admin/chatops/endpoints', {
    query: {
      event_id: params.event_id || undefined,
      provider: params.provider || undefined,
    },
    signal,
  });
}

/**
 * Retrieve a single ChatOps webhook endpoint summary (credentials masked).
 */
export function getChatopsEndpoint(
  endpointId: string,
  signal?: AbortSignal,
): Promise<ChatopsEndpointView> {
  return apiFetch<ChatopsEndpointView>(
    `/api/v1/admin/chatops/endpoints/${encodeURIComponent(endpointId)}`,
    { signal },
  );
}

/**
 * Create a new ChatOps webhook endpoint.
 */
export function createChatopsEndpoint(
  payload: CreateChatopsEndpointRequest,
): Promise<ChatopsEndpointView> {
  return apiFetch<ChatopsEndpointView>('/api/v1/admin/chatops/endpoints', {
    method: 'POST',
    body: payload,
    retryOnTransient: false,
  });
}

/**
 * Update metadata, triggers, thresholds, enabled flag, or rotate secret for an endpoint.
 */
export function updateChatopsEndpoint(
  endpointId: string,
  payload: UpdateChatopsEndpointRequest,
): Promise<ChatopsEndpointView> {
  return apiFetch<ChatopsEndpointView>(
    `/api/v1/admin/chatops/endpoints/${encodeURIComponent(endpointId)}`,
    {
      method: 'PATCH',
      body: payload,
      retryOnTransient: false,
    },
  );
}

/**
 * Delete a ChatOps webhook endpoint and cascade its delivery log.
 */
export function deleteChatopsEndpoint(endpointId: string): Promise<void> {
  return apiFetch<void>(`/api/v1/admin/chatops/endpoints/${encodeURIComponent(endpointId)}`, {
    method: 'DELETE',
    retryOnTransient: false,
  });
}

/**
 * Dispatch an immediate non-PII test alert through the selected ChatOps endpoint.
 */
export function sendChatopsTestPing(endpointId: string): Promise<ChatopsTestPingResponse> {
  return apiFetch<ChatopsTestPingResponse>(
    `/api/v1/admin/chatops/endpoints/${encodeURIComponent(endpointId)}/test`,
    {
      method: 'POST',
      body: {},
      retryOnTransient: false,
    },
  );
}

/**
 * List paginated outbound ChatOps delivery attempts.
 */
export function listChatopsDeliveries(
  params: ListChatopsDeliveriesParams = {},
  signal?: AbortSignal,
): Promise<ChatopsDeliveryListResponse> {
  return apiFetch<ChatopsDeliveryListResponse>('/api/v1/admin/chatops/deliveries', {
    query: {
      endpoint_id: params.endpoint_id || undefined,
      event_id: params.event_id || undefined,
      status: params.status || undefined,
      trigger_type: params.trigger_type || undefined,
      page: params.page,
      page_size: params.page_size,
    },
    signal,
  });
}

export interface ChatopsProviderMeta {
  value: ChatopsProvider;
  label: string;
  destinationHint: string;
}

export const CHATOPS_PROVIDERS: ReadonlyArray<ChatopsProviderMeta> = [
  {
    value: 'discord',
    label: 'Discord',
    destinationHint: 'https://discord.com/api/webhooks/<id>/<token>',
  },
  {
    value: 'slack',
    label: 'Slack',
    destinationHint: 'https://hooks.slack.com/services/<T...>/<B...>/<secret>',
  },
  {
    value: 'telegram',
    label: 'Telegram',
    destinationHint: 'Bot API token stored encrypted at rest + numeric chat ID',
  },
];

export interface ChatopsTriggerMeta {
  value: ChatopsTriggerType;
  label: string;
  description: string;
  globalOnly?: boolean;
}

export const CHATOPS_SUBSCRIBABLE_TRIGGERS: ReadonlyArray<ChatopsTriggerMeta> = [
  {
    value: 'speaker_submission_received',
    label: 'New speaker proposal submitted',
    description: 'Fires immediately when a speaker proposal enters the review queue.',
  },
  {
    value: 'pending_registrations_threshold',
    label: 'Pending registration backlog threshold',
    description: 'Alerts when pending registrations reach the configured threshold.',
  },
  {
    value: 'pending_cfp_threshold',
    label: 'Pending CFP proposal threshold',
    description: 'Alerts when unreviewed speaker proposals reach the configured threshold.',
  },
  {
    value: 'stalled_applications',
    label: 'Stalled unreviewed applications',
    description: 'Alerts when pending applications wait longer than the stale hours threshold.',
  },
  {
    value: 'event_capacity_threshold',
    label: 'Event capacity milestones',
    description: 'Alerts when confirmed attendance reaches configured percentage milestones.',
  },
  {
    value: 'high_volume_seat_release',
    label: 'High-volume RSVP seat releases',
    description: 'Alerts on spikes of seat cancellations or deadline auto-releases.',
  },
  {
    value: 'email_delivery_spike',
    label: 'Email delivery failure spike (global only)',
    description: 'Alerts on platform-wide hourly email delivery failures across all events.',
    globalOnly: true,
  },
];

export const CHATOPS_ALL_TRIGGERS: ReadonlyArray<{
  value: ChatopsTriggerType;
  label: string;
}> = [
  ...CHATOPS_SUBSCRIBABLE_TRIGGERS.map(({ value, label }) => ({ value, label })),
  { value: 'chatops_test', label: 'Manual test ping' },
];

export function chatopsProviderLabel(provider: ChatopsProvider): string {
  switch (provider) {
    case 'discord':
      return 'Discord';
    case 'slack':
      return 'Slack';
    case 'telegram':
      return 'Telegram';
  }
}

export function chatopsTriggerLabel(trigger: ChatopsTriggerType): string {
  return CHATOPS_ALL_TRIGGERS.find((item) => item.value === trigger)?.label ?? trigger;
}

export function chatopsDeliveryStatusLabel(status: ChatopsDeliveryStatus): string {
  switch (status) {
    case 'sent':
      return 'Sent';
    case 'pending':
      return 'Pending retry';
    case 'delivering':
      return 'Delivering';
    case 'failed':
      return 'Failed';
  }
}

export function chatopsDeliveryStatusTone(status: ChatopsDeliveryStatus): StatusTone {
  switch (status) {
    case 'sent':
      return 'success';
    case 'pending':
      return 'warning';
    case 'delivering':
      return 'info';
    case 'failed':
      return 'error';
  }
}

/**
 * Parse a comma-separated list of capacity percentages (1..5 values, each 10..100), returning sorted unique values or null if invalid.
 */
export function parseCapacityPcts(raw: string): number[] | null {
  const trimmed = raw.trim();
  if (!trimmed) return [];
  const parts = trimmed
    .split(',')
    .map((part) => part.trim())
    .filter(Boolean);
  const parsed: number[] = [];
  for (const part of parts) {
    if (!/^\d+$/.test(part)) return null;
    const value = Number(part);
    if (!Number.isInteger(value) || value < 10 || value > 100) return null;
    if (!parsed.includes(value)) parsed.push(value);
  }
  if (parsed.length > 5) return null;
  return parsed.sort((a, b) => a - b);
}

/**
 * Validate allowed webhook prefixes on the client for fast feedback; the backend SSRF guard enforces canonical host/path/IP rules.
 */
export function validateWebhookUrlClient(provider: ChatopsProvider, rawUrl: string): string | null {
  const value = rawUrl.trim();
  if (!value) return 'Enter an HTTPS webhook URL.';
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return 'Enter a valid HTTPS webhook URL.';
  }
  if (parsed.protocol !== 'https:') {
    return 'Webhook URLs must use https://.';
  }
  if (parsed.port && parsed.port !== '443') {
    return 'Webhook URLs must use the standard HTTPS port (443).';
  }
  const host = parsed.hostname.toLowerCase();
  if (provider === 'discord') {
    if (host !== 'discord.com' && host !== 'discordapp.com') {
      return 'Discord webhooks must use discord.com or discordapp.com.';
    }
    if (!parsed.pathname.startsWith('/api/webhooks/')) {
      return 'Discord webhooks must use a /api/webhooks/ path.';
    }
  } else if (provider === 'slack') {
    if (host !== 'hooks.slack.com') {
      return 'Slack webhooks must use hooks.slack.com.';
    }
    if (!parsed.pathname.startsWith('/services/')) {
      return 'Slack webhooks must use a /services/ path.';
    }
  }
  return null;
}
