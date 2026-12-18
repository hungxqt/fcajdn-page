import { EventPersonName } from "../../pages/admin/event-detail/EventListRow";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Activity, Eye, EyeOff, Map, Pin, Plus, Trash2 } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { useRealtimeDirtyNotice } from '../../hooks/useRealtimeDirtyNotice';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextInput } from '../ui/FormFields';
import { LiveStatusBadge } from '../ui/LiveStatusBadge';
import { NativeSelect } from '../ui/NativeSelect';
import { RemoteUpdateNotice } from '../ui/RemoteUpdateNotice';
import { AdminEventPollsManager } from './AdminEventPollsManager';
import {
  deleteAdminEventVenueMap,
  getAdminLiveEventAnalytics,
  getEventVenueMap,
  listEventQuestions,
  moderateAdminEventQuestion,
  upsertAdminEventVenueMap,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type {
  AdminLiveEventAnalyticsView,
  EventQuestionView,
  VenueMapZone,
} from '../../types/api';

const EMPTY_ZONE = (idx: number): VenueMapZone => ({
  id: `zone_${idx}`,
  label: `Zone ${idx}`,
  kind: 'seating',
  x: 40 + ((idx * 30) % 400),
  y: 40,
  width: 180,
  height: 110,
  capacity: 40,
  description: null,
  color_token: 'brand',
});

export function AdminEventLiveOpsTab({ eventId, showTelemetry = true }: { eventId: string; showTelemetry?: boolean }) {
  const [live, setLive] = useState<AdminLiveEventAnalyticsView | null>(null);
  const [questions, setQuestions] = useState<EventQuestionView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [mapTitle, setMapTitle] = useState('Main Venue Floor');
  const [mapWidth, setMapWidth] = useState('1000');
  const [mapHeight, setMapHeight] = useState('600');
  const [zones, setZones] = useState<VenueMapZone[]>([]);
  const [hasExistingMap, setHasExistingMap] = useState(false);
  const [savingMap, setSavingMap] = useState(false);
  const [mapMessage, setMapMessage] = useState<string | null>(null);
  const [mapBaselineJson, setMapBaselineJson] = useState(() =>
    JSON.stringify({ title: 'Main Venue Floor', width: '1000', height: '600', zones: [] }),
  );
  const hasLoadedRef = useRef(false);

  const mapSnapshotJson = useMemo(
    () => JSON.stringify({ title: mapTitle, width: mapWidth, height: mapHeight, zones }),
    [mapTitle, mapWidth, mapHeight, zones],
  );
  const isMapDirty = mapSnapshotJson !== mapBaselineJson;

  const loadLiveTelemetryAndQa = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const [liveRes, qRes] = await Promise.all([
          showTelemetry ? getAdminLiveEventAnalytics(eventId, signal).catch(() => null) : Promise.resolve(null),
          listEventQuestions(eventId, { include_hidden: true, signal }).catch(() => null),
        ]);
        if (signal?.aborted) return;
        if (liveRes && typeof liveRes === 'object' && 'active_presence_count' in liveRes) {
          setLive(liveRes);
        }
        if (qRes && Array.isArray(qRes.data)) {
          setQuestions(qRes.data);
        }
      } catch {
        // Ignore silent live refresh errors.
      }
    },
    [eventId, showTelemetry],
  );

  const reloadVenueMap = useCallback(
    async (signal?: AbortSignal) => {
      const mapRes = await getEventVenueMap(eventId, signal).catch(() => null);
      if (signal?.aborted) return;
      if (mapRes && Array.isArray(mapRes.zones)) {
        const nextBaseline = JSON.stringify({
          title: mapRes.title,
          width: String(mapRes.width),
          height: String(mapRes.height),
          zones: mapRes.zones,
        });
        setHasExistingMap(true);
        setMapTitle(mapRes.title);
        setMapWidth(String(mapRes.width));
        setMapHeight(String(mapRes.height));
        setZones(mapRes.zones);
        setMapBaselineJson(nextBaseline);
      } else {
        setHasExistingMap(false);
        setMapTitle('Main Venue Floor');
        setMapWidth('1000');
        setMapHeight('600');
        setZones([]);
        setMapBaselineJson(
          JSON.stringify({ title: 'Main Venue Floor', width: '1000', height: '600', zones: [] }),
        );
      }
    },
    [eventId],
  );

  const loadAll = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const showLoadError = (err: unknown) => {
        if (!signal?.aborted && !skipSpinner) setError(getFriendlyErrorMessage(err));
        return null;
      };
      const [liveRes, qRes] = await Promise.all([
        showTelemetry ? getAdminLiveEventAnalytics(eventId, signal).catch(showLoadError) : Promise.resolve(null),
        listEventQuestions(eventId, { include_hidden: true, signal }).catch(showLoadError),
      ]);
      if (signal?.aborted) return;
      setLive(liveRes && typeof liveRes === 'object' && 'active_presence_count' in liveRes ? liveRes : null);
      setQuestions(Array.isArray(qRes?.data) ? qRes.data : []);
      if (!skipSpinner) {
        await reloadVenueMap(signal);
      }
      hasLoadedRef.current = true;
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) setLoading(false);
    }
  }, [eventId, reloadVenueMap, showTelemetry]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAll(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAll]);

  useEventStream({
    module: 'realtime.live_qa',
    topics: [`event:${eventId}:qa`, `event:${eventId}:live`],
    enabled: Boolean(eventId),
    onEvent: () => void loadLiveTelemetryAndQa(),
    onResync: () => void loadLiveTelemetryAndQa(),
  });

  const {
    hasRemoteUpdate: hasRemoteMapUpdate,
    dismiss: dismissRemoteMapUpdate,
    markSynced: markMapSynced,
    syncNow: syncLatestMap,
  } = useRealtimeDirtyNotice({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:detail`],
    enabled: Boolean(eventId),
    isDirty: isMapDirty && !savingMap,
    onCleanUpdate: () => void reloadVenueMap(),
  });

  const handleModerate = async (
    questionId: string,
    payload: { is_pinned?: boolean; status?: 'open' | 'answered' | 'hidden' },
  ) => {
    try {
      const updated = await moderateAdminEventQuestion(eventId, questionId, payload);
      setQuestions((prev) => prev.map((q) => (q.id === updated.id ? updated : q)));
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    }
  };

  const handleSaveMap = async (e: FormEvent) => {
    e.preventDefault();
    setSavingMap(true);
    setError(null);
    setMapMessage(null);
    try {
      const saved = await upsertAdminEventVenueMap(eventId, {
        title: mapTitle.trim(),
        width: Number(mapWidth) || 1000,
        height: Number(mapHeight) || 600,
        zones,
      });
      setHasExistingMap(true);
      setZones(saved.zones);
      setMapBaselineJson(
        JSON.stringify({
          title: saved.title,
          width: String(saved.width),
          height: String(saved.height),
          zones: saved.zones,
        }),
      );
      markMapSynced();
      setMapMessage('Venue map saved.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSavingMap(false);
    }
  };

  const handleDeleteMap = async () => {
    setSavingMap(true);
    setError(null);
    setMapMessage(null);
    try {
      await deleteAdminEventVenueMap(eventId);
      setHasExistingMap(false);
      setZones([]);
      setMapBaselineJson(
        JSON.stringify({ title: mapTitle, width: mapWidth, height: mapHeight, zones: [] }),
      );
      markMapSynced();
      setMapMessage('Venue map removed.');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSavingMap(false);
    }
  };

  if (loading) return <LoadingState label="Loading live ops & Q&A..." />;

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {/* F45 Real-Time Live Event Analytics */}
      {live ? (
        <Card compact>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 mb-4">
            <h2 className="section-title m-0 flex items-center gap-2">
              <Activity className="size-5" aria-hidden="true" />
              Live event telemetry
              <LiveStatusBadge module="realtime.live_qa" showWhenPaused={false} />
            </h2>
            <Button size="sm" variant="outline" onClick={() => void loadAll()}>
              Refresh metrics
            </Button>
          </div>
          <div className="grid grid-cols-2 ui-gap-3 wrap-anywhere sm:grid-cols-3">
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Live viewers</div>
              <div className="mt-1 text-xl font-semibold tabular-nums">
                {live.active_presence_count} ({live.typing_count} typing)
              </div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Q&amp;A questions</div>
              <div className="mt-1 text-xl font-semibold tabular-nums">
                {live.qa_open_count} open · {live.qa_answered_count} answered
              </div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Live reactions (1h)</div>
              <div className="mt-1 text-xl font-semibold tabular-nums">{live.reactions_total}</div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Live polls</div>
              <div className="mt-1 text-xl font-semibold tabular-nums">
                {live.open_polls_count} open · {live.unique_poll_voters_count} voters
              </div>
            </ui-card>
          </div>
        </Card>
      ) : null}

      {/* P2-F01 Live Polls & Mini-Quizzes Management */}
      <AdminEventPollsManager eventId={eventId} />

      {/* F32 Q&A Moderation Queue */}
      <Card compact>
        <h2 className="section-title mb-3">Q&amp;A moderation ({questions.length})</h2>
        {questions.length === 0 ? (
          <p className="ui-m-0 text-sm text-text-muted">No Q&amp;A questions submitted yet.</p>
        ) : (
          <div role="region" aria-label="Q&A questions" tabIndex={0} className="grid max-h-112 gap-2 overflow-y-auto p-1">
            {questions.map((q) => (
              <Card compact key={q.id}>
                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <Badge tone={q.status === 'hidden' ? 'destructive' : 'outline'}>{q.status}</Badge>
                      {q.is_pinned ? <Badge tone="ink">Pinned</Badge> : null}
                      {q.is_anonymous ? <Badge tone="neutral">Posted anonymously</Badge> : null}
                      <span className="text-xs font-mono tabular-nums">{q.upvote_count} upvotes</span>
                    </div>
                    <details className="group min-w-0 text-sm">
                      <summary className="min-h-control-sm cursor-pointer py-1">
                        <span className="inline-block max-w-11/12 truncate align-middle group-open:overflow-visible group-open:text-clip group-open:whitespace-pre-wrap group-open:wrap-anywhere" title={q.body}>{q.body}</span>
                      </summary>
                    </details>
                    <div className="ui-m-0 flex min-w-0 flex-wrap gap-x-2 text-xs text-text-subtle">
                      <EventPersonName id={q.author.id} name={q.author.name} />
                      <span>{formatEventDateTime(q.created_at)}</span>
                    </div>
                  </div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Button
                      size="sm"
                      variant={q.is_pinned ? 'primary' : 'outline'}
                      onClick={() => void handleModerate(q.id, { is_pinned: !q.is_pinned })}
                    >
                      <Pin className="size-ext-16" aria-hidden="true" />
                      {q.is_pinned ? 'Unpin' : 'Pin'}
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() =>
                        void handleModerate(q.id, { status: q.status === 'answered' ? 'open' : 'answered' })
                      }
                    >
                      {q.status === 'answered' ? 'Reopen' : 'Mark answered'}
                    </Button>
                    <Button
                      size="sm"
                      variant={q.status === 'hidden' ? 'secondary' : 'destructive-outline'}
                      onClick={() =>
                        void handleModerate(q.id, { status: q.status === 'hidden' ? 'open' : 'hidden' })
                      }
                    >
                      {q.status === 'hidden' ? <Eye className="size-ext-16" aria-hidden="true" /> : <EyeOff className="size-ext-16" aria-hidden="true" />}
                      {q.status === 'hidden' ? 'Restore' : 'Hide'}
                    </Button>
                  </div>
                </div>
              </Card>
            ))}
          </div>
        )}
      </Card>

      {/* F43 Venue Map Builder */}
      <Card compact>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 mb-3">
          <h2 className="section-title m-0 flex items-center gap-2">
            <Map className="size-5" aria-hidden="true" />
            Interactive venue map builder
          </h2>
          {hasExistingMap ? (
            <Button size="sm" variant="destructive-outline" disabled={savingMap} onClick={() => void handleDeleteMap()}>
              <Trash2 className="size-ext-16" aria-hidden="true" />
              Remove map
            </Button>
          ) : null}
        </div>
        {mapMessage ? <Alert tone="success" className="mb-3">{mapMessage}</Alert> : null}
        <RemoteUpdateNotice
          visible={hasRemoteMapUpdate}
          className="mb-3"
          message="Event or venue map details were updated elsewhere. Your unsaved layout edits were preserved."
          onSyncLatest={() => syncLatestMap(() => reloadVenueMap())}
          onDismiss={dismissRemoteMapUpdate}
        />
        <form className="form-stack" onSubmit={handleSaveMap} noValidate>
          <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-3">
            <TextInput
              id="venue-map-title"
              label="Floorplan title"
              required
              value={mapTitle}
              onChange={(e) => setMapTitle(e.target.value)}
            />
            <TextInput
              id="venue-map-width"
              type="number"
              min={200}
              max={2400}
              label="Canvas width"
              value={mapWidth}
              onChange={(e) => setMapWidth(e.target.value)}
            />
            <TextInput
              id="venue-map-height"
              type="number"
              min={200}
              max={2400}
              label="Canvas height"
              value={mapHeight}
              onChange={(e) => setMapHeight(e.target.value)}
            />
          </div>

          <div className="ui-flex ui-items-center ui-justify-between">
            <h3 className="ui-m-0 text-sm font-semibold text-text-strong">Zones ({zones.length})</h3>
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => setZones((prev) => [...prev, EMPTY_ZONE(prev.length + 1)])}
            >
              <Plus className="size-ext-16" aria-hidden="true" />
              Add zone
            </Button>
          </div>

          <div role="region" aria-label="Venue map zones" tabIndex={0} className="grid max-h-80 gap-2 overflow-y-auto p-1">
          {zones.map((zone, index) => (
            <Card compact key={`${zone.id}-${index}`} className="grid grid-cols-1 ui-gap-2 sm:grid-cols-6 items-end">
              <TextInput
                id={`zone-label-${index}`}
                label="Label"
                value={zone.label}
                onChange={(e) =>
                  setZones((prev) =>
                    prev.map((z, i) => (i === index ? { ...z, label: e.target.value } : z)),
                  )
                }
              />
              <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
                <span>Kind</span>
                <NativeSelect
                  value={zone.kind}
                  onChange={(e) =>
                    setZones((prev) =>
                      prev.map((z, i) =>
                        i === index ? { ...z, kind: e.target.value as VenueMapZone['kind'] } : z,
                      ),
                    )
                  }
                >
                  <option value="stage">Stage</option>
                  <option value="seating">Seating</option>
                  <option value="check_in">Check-in</option>
                  <option value="booth">Booth</option>
                  <option value="restroom">Restroom</option>
                  <option value="exit">Exit</option>
                  <option value="other">Other</option>
                </NativeSelect>
              </label>
              <TextInput
                id={`zone-x-${index}`}
                type="number"
                label="X"
                value={String(zone.x)}
                onChange={(e) =>
                  setZones((prev) =>
                    prev.map((z, i) => (i === index ? { ...z, x: Number(e.target.value) || 0 } : z)),
                  )
                }
              />
              <TextInput
                id={`zone-y-${index}`}
                type="number"
                label="Y"
                value={String(zone.y)}
                onChange={(e) =>
                  setZones((prev) =>
                    prev.map((z, i) => (i === index ? { ...z, y: Number(e.target.value) || 0 } : z)),
                  )
                }
              />
              <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
                <span>Color</span>
                <NativeSelect
                  value={zone.color_token}
                  onChange={(e) =>
                    setZones((prev) =>
                      prev.map((z, i) =>
                        i === index
                          ? { ...z, color_token: e.target.value as VenueMapZone['color_token'] }
                          : z,
                      ),
                    )
                  }
                >
                  <option value="brand">Brand</option>
                  <option value="accent">Accent</option>
                  <option value="success">Success</option>
                  <option value="warning">Warning</option>
                  <option value="neutral">Neutral</option>
                </NativeSelect>
              </label>
              <Button
                type="button"
                size="sm"
                variant="destructive-outline"
                onClick={() => setZones((prev) => prev.filter((_, i) => i !== index))}
              >
                Remove
              </Button>
            </Card>
          ))}
          </div>

          <div className="ui-flex justify-end">
            <Button type="submit" loading={savingMap}>Save venue map</Button>
          </div>
        </form>
      </Card>
    </div>
  );
}
