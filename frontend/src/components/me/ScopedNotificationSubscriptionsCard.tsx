import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Bell, Trash2 } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { NativeSelect } from '../ui/NativeSelect';
import { TextInput } from '../ui/FormFields';
import {
  deleteNotificationSubscription,
  listNotificationSubscriptions,
  listPublicSeries,
  upsertNotificationSubscription,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventSeriesView, SubscriptionPreferenceView } from '../../types/api';

export function ScopedNotificationSubscriptionsCard() {
  const [subscriptions, setSubscriptions] = useState<SubscriptionPreferenceView[]>([]);
  const [seriesList, setSeriesList] = useState<EventSeriesView[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const [selectedSeriesId, setSelectedSeriesId] = useState('');
  const [topicTagInput, setTopicTagInput] = useState('');

  const loadData = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const [subsRes, seriesRes] = await Promise.all([
        listNotificationSubscriptions(signal),
        listPublicSeries(false, signal).catch(() => ({ data: [] as EventSeriesView[] })),
      ]);
      setSubscriptions(Array.isArray(subsRes?.data) ? subsRes.data : []);
      setSeriesList(Array.isArray(seriesRes?.data) ? seriesRes.data : []);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadData(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadData]);

  const handleSubscribeSeries = async (e: FormEvent) => {
    e.preventDefault();
    if (!selectedSeriesId || saving) return;
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      await upsertNotificationSubscription({ series_id: selectedSeriesId, email_enabled: true });
      setSelectedSeriesId('');
      setMessage('Series notification subscription added.');
      await loadData();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const handleSubscribeTag = async (e: FormEvent) => {
    e.preventDefault();
    const tag = topicTagInput.trim().toLowerCase();
    if (!tag || saving) return;
    setSaving(true);
    setError(null);
    setMessage(null);
    try {
      await upsertNotificationSubscription({ topic_tag: tag, email_enabled: true });
      setTopicTagInput('');
      setMessage(`Subscribed to #${tag} event notifications.`);
      await loadData();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const handleToggle = async (sub: SubscriptionPreferenceView) => {
    if (saving) return;
    setSaving(true);
    setError(null);
    try {
      await upsertNotificationSubscription({
        series_id: sub.series_id ?? undefined,
        topic_tag: sub.topic_tag ?? undefined,
        email_enabled: !sub.email_enabled,
      });
      await loadData();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (id: string) => {
    if (saving) return;
    setSaving(true);
    setError(null);
    try {
      await deleteNotificationSubscription(id);
      setSubscriptions((prev) => prev.filter((item) => item.id !== id));
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Card>
      <h3 className="section-title [margin-bottom:var(--spacing-0-5)] flex items-center gap-2">
        <Bell className="size-ext-16" aria-hidden="true" />
        Topic &amp; series email subscriptions
      </h3>
      <p className="text-sm text-text-muted ui-m-0">
        Follow specific event series or topic tags to receive notifications when matching events publish.
      </p>

      {error ? <Alert tone="destructive" className="mt-3">{error}</Alert> : null}
      {message ? <Alert tone="success" className="mt-3">{message}</Alert> : null}

      <div className="mt-4 grid grid-cols-1 ui-gap-4 md:grid-cols-2">
        <form className="ui-flex ui-items-end ui-gap-2" onSubmit={handleSubscribeSeries}>
          <label className="flex-1 min-w-0 ui-flex ui-flex-col ui-gap-1 text-sm font-medium text-text-default">
            <span>Follow a series</span>
            <NativeSelect
              value={selectedSeriesId}
              onChange={(e) => setSelectedSeriesId(e.target.value)}
            >
              <option value="">Select series...</option>
              {seriesList.map((series) => (
                <option key={series.id} value={series.id}>
                  {series.title}
                </option>
              ))}
            </NativeSelect>
          </label>
          <Button type="submit" size="sm" disabled={!selectedSeriesId || saving}>
            Follow
          </Button>
        </form>

        <form className="ui-flex ui-items-end ui-gap-2" onSubmit={handleSubscribeTag}>
          <div className="flex-1 min-w-0">
            <TextInput
              id="scoped-sub-tag-input"
              label="Follow a topic tag"
              placeholder="e.g. rust or serverless"
              maxLength={50}
              value={topicTagInput}
              onChange={(e) => setTopicTagInput(e.target.value)}
            />
          </div>
          <Button type="submit" size="sm" disabled={!topicTagInput.trim() || saving}>
            Follow
          </Button>
        </form>
      </div>

      <div className="mt-4 ui-flex ui-flex-col ui-gap-2">
        {loading ? (
          <LoadingState label="Loading scoped subscriptions..." />
        ) : subscriptions.length === 0 ? (
          <p className="ui-m-0 text-sm text-text-subtle">
            You have no topic or series subscriptions yet.
          </p>
        ) : (
          subscriptions.map((sub) => (
            <Card compact key={sub.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
              <div>
                <div className="font-medium text-text-strong">
                  {sub.series_title ? `Series: ${sub.series_title}` : `#${sub.topic_tag}`}
                </div>
                <div className="text-xs text-text-subtle">
                  {sub.email_enabled ? 'Email enabled' : 'Paused'}
                </div>
              </div>
              <div className="ui-flex ui-items-center ui-gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant={sub.email_enabled ? 'outline' : 'primary'}
                  disabled={saving}
                  onClick={() => void handleToggle(sub)}
                >
                  {sub.email_enabled ? 'Pause' : 'Resume'}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="destructive-outline"
                  disabled={saving}
                  aria-label="Remove subscription"
                  onClick={() => void handleDelete(sub.id)}
                >
                  <Trash2 className="size-ext-16" aria-hidden="true" />
                </Button>
              </div>
            </Card>
          ))
        )}
      </div>
    </Card>
  );
}
