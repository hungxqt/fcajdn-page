import { useCallback, useEffect, useRef, useState } from 'react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { LoadingState } from '../ui/Feedback';
import { AttributionFunnelSection } from './AttributionFunnelSection';
import { ReferralCodesManagerPanel } from './ReferralCodesManagerModal';
import { getAdminEventAttribution } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { AdminEventView, EventAttributionOverviewView } from '../../types/api';

export interface AdminEventAttributionTabProps {
  event: AdminEventView;
  isGlobalAdmin: boolean;
}

export function AdminEventAttributionTab({ event, isGlobalAdmin }: AdminEventAttributionTabProps) {
  const [overview, setOverview] = useState<EventAttributionOverviewView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const overviewRef = useRef(overview);
  useEffect(() => {
    overviewRef.current = overview;
  }, [overview]);

  const loadAttribution = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && overviewRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const data = await getAdminEventAttribution(event.id, signal);
      if (!signal?.aborted) {
        setOverview(data);
        setError(null);
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [event.id]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAttribution(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAttribution]);

  useEventStream({
    module: 'realtime.analytics',
    topics: [`event:${event.id}:attribution`],
    onEvent: () => void loadAttribution(undefined, true),
    onResync: () => void loadAttribution(undefined, true),
  });

  return (
    <div className="ui-flex ui-flex-col ui-gap-5">
      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading && !overview ? (
        <LoadingState label="Loading event attribution..." />
      ) : overview ? (
        <AttributionFunnelSection
          title="Event acquisition & conversion funnel"
          attributionSummary={{
            total_attributed_applicants: overview.total_attributed_applicants,
            by_channel: overview.by_channel,
            top_sources: overview.top_sources,
            top_campaigns: overview.top_campaigns,
          }}
          totalApplicantsHint={overview.total_applicants}
        />
      ) : null}

      <ReferralCodesManagerPanel
        fixedEventId={event.id}
        fixedEventTitle={event.title}
        isGlobalAdmin={isGlobalAdmin}
        onCodesChanged={() => void loadAttribution()}
      />
    </div>
  );
}
