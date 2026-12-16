import { useCallback, useEffect, useRef, useState } from 'react';
import { BellRing, Pencil, Plus, Send, Trash2, Webhook } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
} from '../../components/admin/AdminPage';
import {
  ChatopsDeliveryLogTable,
  type ChatopsDeliveryFilters,
} from '../../components/admin/chatops/ChatopsDeliveryLogTable';
import { ChatopsEndpointModal } from '../../components/admin/chatops/ChatopsEndpointModal';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { StatusPill } from '../../components/ui/StatusPill';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/shadcn/tabs';
import { apiFetch } from '../../lib/api';
import {
  CHATOPS_PROVIDERS,
  chatopsProviderLabel,
  chatopsTriggerLabel,
  deleteChatopsEndpoint,
  listChatopsDeliveries,
  listChatopsEndpoints,
  sendChatopsTestPing,
} from '../../lib/chatopsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminEventSummaryView,
  ChatopsDeliveryListResponse,
  ChatopsDeliveryStatus,
  ChatopsEndpointView,
  ChatopsProvider,
  ChatopsTriggerType,
  ListResponse,
} from '../../types/api';

type ChatopsTab = 'endpoints' | 'deliveries';

function endpointStatusPill(endpoint: ChatopsEndpointView) {
  if (endpoint.auto_disabled_reason) {
    return <StatusPill tone="error">Auto-disabled</StatusPill>;
  }
  if (endpoint.is_enabled) {
    return <StatusPill tone="success">Active</StatusPill>;
  }
  return <StatusPill tone="neutral">Paused</StatusPill>;
}

export function AdminChatopsPage() {
  useDocumentTitle('ChatOps webhooks');
  const [searchParams, setSearchParams] = useSearchParams();

  const activeTab: ChatopsTab =
    searchParams.get('tab') === 'deliveries' ? 'deliveries' : 'endpoints';
  const eventFilter = searchParams.get('event_id') || '';
  const providerFilter = (searchParams.get('provider') || '') as '' | ChatopsProvider;
  const deliveryEndpointId = searchParams.get('endpoint_id') || '';
  const deliveryStatus = (searchParams.get('status') || '') as '' | ChatopsDeliveryStatus;
  const deliveryTriggerType = (searchParams.get('trigger_type') || '') as '' | ChatopsTriggerType;
  const deliveryPage = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [endpoints, setEndpoints] = useState<ChatopsEndpointView[]>([]);
  const [maxEndpoints, setMaxEndpoints] = useState(20);
  const [chatopsEnabled, setChatopsEnabled] = useState(true);
  const [endpointsLoading, setEndpointsLoading] = useState(true);
  const [endpointsError, setEndpointsError] = useState<string | null>(null);

  const [events, setEvents] = useState<AdminEventSummaryView[]>([]);

  const [deliveryResult, setDeliveryResult] = useState<ChatopsDeliveryListResponse | null>(null);
  const [deliveriesLoading, setDeliveriesLoading] = useState(false);
  const [deliveriesError, setDeliveriesError] = useState<string | null>(null);
  const [deliveryRefreshKey, setDeliveryRefreshKey] = useState(0);

  const [actionBanner, setActionBanner] = useState<{
    tone: 'success' | 'destructive' | 'info';
    text: string;
  } | null>(null);
  const [testingEndpointId, setTestingEndpointId] = useState<string | null>(null);

  const [modalOpen, setModalOpen] = useState(false);
  const [editingEndpoint, setEditingEndpoint] = useState<ChatopsEndpointView | null>(null);
  const [reEnableMode, setReEnableMode] = useState(false);
  const [deletingEndpoint, setDeletingEndpoint] = useState<ChatopsEndpointView | null>(null);
  const [deletingBusy, setDeletingBusy] = useState(false);
  const endpointsLoadedRef = useRef(false);
  const deliveriesLoadedRef = useRef(false);
  const silentDeliveriesControllerRef = useRef<AbortController | null>(null);

  const loadEndpoints = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && endpointsLoadedRef.current;
      if (!skipSpinner) {
        setEndpointsLoading(true);
        setEndpointsError(null);
      }
      try {
        const res = await listChatopsEndpoints(
          {
            event_id: eventFilter || undefined,
            provider: providerFilter || undefined,
          },
          signal,
        );
        if (signal?.aborted) return;
        setEndpoints(Array.isArray(res.endpoints) ? res.endpoints : []);
        setMaxEndpoints(res.max_endpoints ?? 20);
        setChatopsEnabled(res.chatops_enabled !== false);
        setEndpointsError(null);
        endpointsLoadedRef.current = true;
      } catch (err) {
        if (signal?.aborted) return;
        if (!skipSpinner) setEndpointsError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && !skipSpinner) setEndpointsLoading(false);
      }
    },
    [eventFilter, providerFilter],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadEndpoints(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadEndpoints]);

  useEffect(() => {
    const controller = new AbortController();
    apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
      query: { page_size: 100 },
      signal: controller.signal,
    })
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.data)) {
          setEvents(res.data);
        }
      })
      .catch(() => {
        // Optional scope dropdown list; global webhooks remain configurable without events.
      });
    return () => controller.abort();
  }, []);

  useEffect(() => {
    if (activeTab !== 'deliveries') return;
    const controller = new AbortController();
    Promise.resolve()
      .then(async () => {
        if (controller.signal.aborted) return;
        setDeliveriesLoading(true);
        setDeliveriesError(null);
        const res = await listChatopsDeliveries(
          {
            endpoint_id: deliveryEndpointId || undefined,
            event_id: eventFilter || undefined,
            status: deliveryStatus || undefined,
            trigger_type: deliveryTriggerType || undefined,
            page: deliveryPage,
            page_size: 20,
          },
          controller.signal,
        );
        if (!controller.signal.aborted) {
          setDeliveryResult(res);
          deliveriesLoadedRef.current = true;
        }
      })
      .catch((err) => {
        if (!controller.signal.aborted) {
          setDeliveriesError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setDeliveriesLoading(false);
      });
    return () => {
      controller.abort();
      silentDeliveriesControllerRef.current?.abort();
    };
  }, [
    activeTab,
    deliveryEndpointId,
    eventFilter,
    deliveryStatus,
    deliveryTriggerType,
    deliveryPage,
    deliveryRefreshKey,
  ]);

  const reloadDeliveriesSilent = useCallback(() => {
    if (activeTab !== 'deliveries' || !deliveriesLoadedRef.current) return;
    silentDeliveriesControllerRef.current?.abort();
    const controller = new AbortController();
    silentDeliveriesControllerRef.current = controller;
    void listChatopsDeliveries(
      {
        endpoint_id: deliveryEndpointId || undefined,
        event_id: eventFilter || undefined,
        status: deliveryStatus || undefined,
        trigger_type: deliveryTriggerType || undefined,
        page: deliveryPage,
        page_size: 20,
      },
      controller.signal,
    )
      .then((res) => {
        if (!controller.signal.aborted) {
          setDeliveryResult(res);
          setDeliveriesError(null);
        }
      })
      .catch(() => {
        // Ignore silent background sync errors.
      })
      .finally(() => {
        if (silentDeliveriesControllerRef.current === controller) {
          silentDeliveriesControllerRef.current = null;
        }
      });
  }, [
    activeTab,
    deliveryEndpointId,
    deliveryPage,
    deliveryStatus,
    deliveryTriggerType,
    eventFilter,
  ]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:chatops'],
    onEvent: () => {
      void loadEndpoints(undefined, true);
      reloadDeliveriesSilent();
    },
    onResync: () => {
      void loadEndpoints(undefined, true);
      reloadDeliveriesSilent();
    },
  });

  const updateParams = (patch: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    for (const [key, value] of Object.entries(patch)) {
      if (value) next.set(key, value);
      else next.delete(key);
    }
    setSearchParams(next);
  };

  const openCreateModal = () => {
    setEditingEndpoint(null);
    setReEnableMode(false);
    setModalOpen(true);
  };

  const openEditModal = (endpoint: ChatopsEndpointView, reEnable = false) => {
    setEditingEndpoint(endpoint);
    setReEnableMode(reEnable);
    setModalOpen(true);
  };

  const handleSaved = (saved: ChatopsEndpointView, isEdit: boolean) => {
    setModalOpen(false);
    setActionBanner({
      tone: 'success',
      text: isEdit
        ? `Updated ChatOps endpoint "${saved.name}".`
        : `Created ChatOps endpoint "${saved.name}".`,
    });
    void loadEndpoints();
  };

  const handleTestPing = async (endpoint: ChatopsEndpointView) => {
    setTestingEndpointId(endpoint.id);
    setActionBanner(null);
    try {
      const res = await sendChatopsTestPing(endpoint.id);
      const delivery = res.delivery;
      setActionBanner({
        tone: delivery.status === 'sent' ? 'success' : 'info',
        text:
          delivery.status === 'sent'
            ? `Test ping delivered to "${endpoint.name}" (HTTP ${delivery.http_status ?? 200}).`
            : `Test ping queued for "${endpoint.name}" (${delivery.status}). Check Delivery History for final status.`,
      });
      setDeliveryRefreshKey((value) => value + 1);
      void loadEndpoints();
    } catch (err) {
      setActionBanner({
        tone: 'destructive',
        text: getFriendlyErrorMessage(err),
      });
    } finally {
      setTestingEndpointId(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deletingEndpoint || deletingBusy) return;
    setDeletingBusy(true);
    try {
      await deleteChatopsEndpoint(deletingEndpoint.id);
      setActionBanner({
        tone: 'success',
        text: `Deleted ChatOps endpoint "${deletingEndpoint.name}".`,
      });
      setDeletingEndpoint(null);
      void loadEndpoints();
      setDeliveryRefreshKey((value) => value + 1);
    } catch (err) {
      setActionBanner({
        tone: 'destructive',
        text: getFriendlyErrorMessage(err),
      });
      setDeletingEndpoint(null);
    } finally {
      setDeletingBusy(false);
    }
  };

  const autoDisabledEndpoints = endpoints.filter((ep) => Boolean(ep.auto_disabled_reason));
  const atEndpointCap = endpoints.length >= maxEndpoints && !eventFilter && !providerFilter;
  const createDisabled = endpointsLoading || Boolean(endpointsError) || !chatopsEnabled || atEndpointCap;
  const createHelp = endpointsLoading
    ? 'Checking whether webhook endpoints can be added…'
    : endpointsError
      ? 'Retry loading the endpoints to check whether you can add one.'
      : !chatopsEnabled
        ? <>ChatOps webhook delivery is disabled. Set <code className="wrap-anywhere">CHATOPS_ENABLED=true</code> and configure <code className="wrap-anywhere">CHATOPS_ENCRYPTION_KEY</code> to add an endpoint.</>
        : atEndpointCap
          ? `Maximum limit of ${maxEndpoints} ChatOps endpoints reached. Remove an existing endpoint to add another.`
          : null;

  const deliveryFilters: ChatopsDeliveryFilters = {
    endpoint_id: deliveryEndpointId,
    event_id: eventFilter,
    status: deliveryStatus,
    trigger_type: deliveryTriggerType,
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="ChatOps webhooks"
        description="Deliver real-time operational alerts to Discord, Slack, or Telegram without leaking attendee or speaker PII."
        meta={
          <span>
            Configured endpoints:{' '}
            <strong className="text-text-strong tabular-nums">
              {endpoints.length} / {maxEndpoints}
            </strong>
          </span>
        }
        actions={
          <div className="grid min-w-0 justify-items-start gap-2">
            <Button
              type="button"
              size="lg"
              disabled={createDisabled}
              aria-describedby={createHelp ? 'chatops-create-help' : undefined}
              onClick={openCreateModal}
            >
              <Plus size={16} aria-hidden="true" />
              Add webhook endpoint
            </Button>
            <div role="status">
              {createHelp ? <p id="chatops-create-help" className="m-0 max-w-xs text-sm text-text-muted">{createHelp}</p> : null}
            </div>
          </div>
        }
      />

      {autoDisabledEndpoints.length > 0 ? (
        <Alert
          tone="warning"
          title={`${autoDisabledEndpoints.length} endpoint${autoDisabledEndpoints.length === 1 ? ' was' : 's were'} auto-disabled by the circuit breaker`}
          action={
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => openEditModal(autoDisabledEndpoints[0], true)}
            >
              Re-enable &amp; rotate secret
            </Button>
          }
        >
          {autoDisabledEndpoints[0].name}: {autoDisabledEndpoints[0].auto_disabled_reason}
        </Alert>
      ) : null}

      <div aria-live="polite" className="min-h-0">
        {actionBanner ? <Alert tone={actionBanner.tone}>{actionBanner.text}</Alert> : null}
      </div>

      <Tabs
        value={activeTab}
        onValueChange={(next) =>
          updateParams({ tab: next === 'deliveries' ? 'deliveries' : null, page: null })
        }
      >
        <TabsList aria-label="ChatOps sections">
          <TabsTrigger value="endpoints">
            Endpoints ({endpoints.length})
          </TabsTrigger>
          <TabsTrigger value="deliveries">Delivery history</TabsTrigger>
        </TabsList>

        <TabsContent value="endpoints" className="ui-flex ui-flex-col ui-gap-4">
          <AdminFilterBar>
            <AdminFilterField label="Event scope" htmlFor="chatops-filter-event">
              <NativeSelect
                id="chatops-filter-event"
                value={eventFilter}
                onChange={(e) => updateParams({ event_id: e.target.value || null, page: null })}
              >
                <option value="">All scopes (global + event)</option>
                {events.map((ev) => (
                  <option key={ev.id} value={ev.id}>
                    {ev.title}
                  </option>
                ))}
              </NativeSelect>
            </AdminFilterField>

            <AdminFilterField label="Provider" htmlFor="chatops-filter-provider">
              <NativeSelect
                id="chatops-filter-provider"
                value={providerFilter}
                onChange={(e) => updateParams({ provider: e.target.value || null })}
              >
                <option value="">All providers</option>
                {CHATOPS_PROVIDERS.map((item) => (
                  <option key={item.value} value={item.value}>
                    {item.label}
                  </option>
                ))}
              </NativeSelect>
            </AdminFilterField>
          </AdminFilterBar>

          {endpointsError ? <Alert tone="destructive">{endpointsError}</Alert> : null}

          {endpointsLoading ? (
            <LoadingState label="Loading ChatOps endpoints…" />
          ) : endpoints.length === 0 ? (
            <EmptyState
              title="No ChatOps webhook endpoints configured"
              description="Connect Discord, Slack, or Telegram to receive real-time review queue, CFP, capacity, and email spike alerts."
              action={
                <Button type="button" disabled={!chatopsEnabled} onClick={openCreateModal}>
                  <Webhook size={16} aria-hidden="true" />
                  Add webhook endpoint
                </Button>
              }
            />
          ) : (
            <div className="ui-flex ui-flex-col ui-gap-4">
              {endpoints.map((ep) => (
                <Card key={ep.id}>
                  <div className="ui-flex ui-flex-col ui-gap-4">
                    <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                      <div className="ui-flex min-w-0 ui-flex-col gap-1">
                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                          <h2 className="ui-m-0 text-lg font-semibold text-text-strong">
                            {ep.name}
                          </h2>
                          <Badge tone="neutral">{chatopsProviderLabel(ep.provider)}</Badge>
                          {endpointStatusPill(ep)}
                        </div>
                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 text-sm text-text-muted">
                          <span>
                            Scope:{' '}
                            {ep.event_id && ep.event_title ? (
                              <Link
                                to={`/admin/events/${encodeURIComponent(ep.event_id)}`}
                                className="underline underline-offset-4"
                              >
                                {ep.event_title}
                              </Link>
                            ) : (
                              'Global (all events)'
                            )}
                          </span>
                          <span>
                            Credential: <code className="text-xs">{ep.secret_hint}</code>
                          </span>
                          {ep.provider === 'telegram' && ep.telegram_chat_id !== null ? (
                            <span className="tabular-nums">
                              Chat ID: <code>{ep.telegram_chat_id}</code>
                              {ep.telegram_thread_id !== null
                                ? ` · Topic ${ep.telegram_thread_id}`
                                : ''}
                            </span>
                          ) : null}
                        </div>
                      </div>

                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          loading={testingEndpointId === ep.id}
                          disabled={!chatopsEnabled}
                          aria-label={`Send test ping to ${ep.name}`}
                          onClick={() => void handleTestPing(ep)}
                        >
                          <Send size={14} aria-hidden="true" />
                          Send test ping
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            updateParams({ tab: 'deliveries', endpoint_id: ep.id, page: '1' })
                          }
                        >
                          <BellRing size={14} aria-hidden="true" />
                          Deliveries
                        </Button>
                        {ep.auto_disabled_reason ? (
                          <Button
                            type="button"
                            size="sm"
                            variant="primary"
                            onClick={() => openEditModal(ep, true)}
                          >
                            <Pencil size={14} aria-hidden="true" />
                            Re-enable &amp; rotate secret
                          </Button>
                        ) : (
                          <Button
                            type="button"
                            size="sm"
                            variant="secondary"
                            aria-label={`Edit ${ep.name}`}
                            onClick={() => openEditModal(ep, false)}
                          >
                            <Pencil size={14} aria-hidden="true" />
                            Edit
                          </Button>
                        )}
                        <Button
                          type="button"
                          size="sm"
                          variant="destructive"
                          aria-label={`Delete ${ep.name}`}
                          onClick={() => setDeletingEndpoint(ep)}
                        >
                          <Trash2 size={14} aria-hidden="true" />
                          Delete
                        </Button>
                      </div>
                    </div>

                    {ep.auto_disabled_reason ? (
                      <Alert tone="warning" title="Paused by circuit breaker">
                        {ep.auto_disabled_reason} ({ep.consecutive_failures} consecutive failures).
                      </Alert>
                    ) : null}

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <span className="text-xs font-medium text-text-muted">Triggers:</span>
                      {ep.enabled_triggers.map((trigger) => (
                        <Badge key={trigger} tone="outline">
                          {chatopsTriggerLabel(trigger)}
                        </Badge>
                      ))}
                    </div>

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-4 text-xs text-text-muted tabular-nums">
                      <span>
                        Last delivery:{' '}
                        {ep.last_delivery_at ? formatEventDateTime(ep.last_delivery_at) : 'Never'}
                      </span>
                      <span>Consecutive failures: {ep.consecutive_failures}</span>
                    </div>
                  </div>
                </Card>
              ))}
            </div>
          )}
        </TabsContent>

        <TabsContent value="deliveries">
          <ChatopsDeliveryLogTable
            deliveries={deliveryResult?.data ?? []}
            meta={deliveryResult?.meta}
            loading={deliveriesLoading}
            errorMsg={deliveriesError}
            endpoints={endpoints}
            events={events}
            filters={deliveryFilters}
            onFilterChange={(patch) =>
              updateParams({
                tab: 'deliveries',
                endpoint_id:
                  patch.endpoint_id !== undefined
                    ? patch.endpoint_id || null
                    : deliveryEndpointId || null,
                event_id:
                  patch.event_id !== undefined ? patch.event_id || null : eventFilter || null,
                status:
                  patch.status !== undefined ? patch.status || null : deliveryStatus || null,
                trigger_type:
                  patch.trigger_type !== undefined
                    ? patch.trigger_type || null
                    : deliveryTriggerType || null,
                page: '1',
              })
            }
            onClearFilters={() =>
              updateParams({
                tab: 'deliveries',
                endpoint_id: null,
                event_id: null,
                status: null,
                trigger_type: null,
                page: null,
              })
            }
            onPageChange={(nextPage) =>
              updateParams({ tab: 'deliveries', page: String(nextPage) })
            }
          />
        </TabsContent>
      </Tabs>

      <ChatopsEndpointModal
        open={modalOpen}
        initialEndpoint={editingEndpoint}
        events={events}
        defaultEventId={eventFilter || null}
        reEnableMode={reEnableMode}
        onClose={() => setModalOpen(false)}
        onSaved={handleSaved}
      />

      <ConfirmDialog
        open={deletingEndpoint !== null}
        title="Delete ChatOps webhook endpoint?"
        description={
          deletingEndpoint
            ? `Permanently delete "${deletingEndpoint.name}" and its delivery history? This cannot be undone.`
            : ''
        }
        confirmLabel="Delete endpoint"
        destructive
        busy={deletingBusy}
        onCancel={() => setDeletingEndpoint(null)}
        onConfirm={() => void handleConfirmDelete()}
      />
    </AdminPage>
  );
}
