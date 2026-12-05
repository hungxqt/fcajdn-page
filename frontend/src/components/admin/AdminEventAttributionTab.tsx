import { useCallback, useEffect, useState } from 'react';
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

  const loadAttribution = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const data = await getAdminEventAttribution(event.id, signal);
      setOverview(data);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      setLoading(false);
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
