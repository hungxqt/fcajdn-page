import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { HorizontalDistributionList } from '../../components/analytics/HorizontalDistributionList';
import { ImpactMetricTile } from '../../components/analytics/ImpactMetricTile';
import { PeriodTrendChart } from '../../components/analytics/PeriodTrendChart';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import {
  getPublicCommunityImpact,
  type PublicImpactWindow,
  type ReportingGranularity,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { PublicCommunityImpactView } from '../../types/api';

const WINDOW_OPTIONS: ReadonlyArray<{ value: PublicImpactWindow; label: string }> = [
  { value: '12m', label: 'Last 12 months' },
  { value: '6m', label: 'Last 6 months' },
  { value: 'all', label: 'All time' },
];

const GRANULARITY_OPTIONS: ReadonlyArray<{ value: ReportingGranularity; label: string }> = [
  { value: 'monthly', label: 'Monthly' },
  { value: 'quarterly', label: 'Quarterly' },
  { value: 'yearly', label: 'Yearly' },
];

function formatGeneratedAt(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toLocaleString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function CommunityImpactPage() {
  useDocumentTitle('Community impact');
  const [windowFilter, setWindowFilter] = useState<PublicImpactWindow>('12m');
  const [granularity, setGranularity] = useState<ReportingGranularity>('monthly');
  const [data, setData] = useState<PublicCommunityImpactView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const dataRef = useRef(data);
  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  const heroHeadingId = useId();
  const periodLabelId = useId();
  const granularityLabelId = useId();
  const trendHeadingId = useId();
  const pillarsHeadingId = useId();
  const seriesHeadingId = useId();
  const seriesCaptionId = useId();
  const tagsHeadingId = useId();

  const loadImpact = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && dataRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const result = await getPublicCommunityImpact({
          window: windowFilter,
          granularity,
          signal,
        });
        if (!signal?.aborted) {
          setData(result);
          setError(null);
        }
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!skipSpinner) setLoading(false);
      }
    },
    [windowFilter, granularity],
  );

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadImpact(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadImpact]);

  useEventStream({
    module: 'realtime.community',
    topics: ['community:impact'],
    onEvent: () => void loadImpact(undefined, true),
    onResync: () => void loadImpact(undefined, true),
  });

  const timelineData =
    data?.timeline.map((point) => ({
      periodKey: point.period_key,
      eventsCount: point.events_count,
      uniqueParticipants: point.unique_participants,
      newParticipants: point.new_participants,
      returningParticipants: point.returning_participants,
      knowledgeSharingHours: point.knowledge_sharing_hours,
    })) ?? [];

  const totalLiveInteractions = data
    ? data.headline.total_qa_questions +
      data.headline.total_reactions +
      data.headline.total_poll_votes
    : 0;

  return (
    <div className="ui-flex flex-col gap-6">
      <section aria-labelledby={heroHeadingId} className="analytics-hero-band">
        <div className="ui-flex ui-flex-col ui-gap-4 lg:flex-row lg:items-end lg:justify-between">
          <div className="min-w-0 max-w-2xl">
            <h1
              id={heroHeadingId}
              className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-4xl"
            >
              Community Impact Dashboard
            </h1>
            <p className="ui-m-0 mt-2 text-sm text-text-muted sm:text-base">
              Verified aggregate metrics across meetups, workshops, community speakers, volunteers,
              open technical resources, and member topic demand.
            </p>
            {data ? (
              <div className="analytics-pill-row mt-4">
                <span className="analytics-meta-pill">Timezone: {data.timezone}</span>
              </div>
            ) : null}
            {data ? (
              <p className="ui-m-0 mt-2 text-xs text-text-muted">
                Updated <time dateTime={data.generated_at}>{formatGeneratedAt(data.generated_at)}</time>
              </p>
            ) : null}
          </div>

          <div className="ui-flex min-w-0 flex-col ui-gap-3">
            <div>
              <p id={periodLabelId} className="ui-m-0 mb-1 text-sm font-medium text-text-strong">Period</p>
              <div role="group" aria-labelledby={periodLabelId} className="analytics-segmented-group">
                {WINDOW_OPTIONS.map((opt) => (
                  <Button
                    key={opt.value}
                    variant={windowFilter === opt.value ? 'primary' : 'outline'}
                    size="sm"
                    className="analytics-control-minh"
                    aria-pressed={windowFilter === opt.value}
                    onClick={() => setWindowFilter(opt.value)}
                  >
                    {opt.label}
                  </Button>
                ))}
              </div>
            </div>
            <div>
              <p id={granularityLabelId} className="ui-m-0 mb-1 text-sm font-medium text-text-strong">Group by</p>
              <div role="group" aria-labelledby={granularityLabelId} className="analytics-segmented-group">
                {GRANULARITY_OPTIONS.map((opt) => (
                  <Button
                    key={opt.value}
                    variant={granularity === opt.value ? 'primary' : 'outline'}
                    size="sm"
                    className="analytics-control-minh"
                    aria-pressed={granularity === opt.value}
                    onClick={() => setGranularity(opt.value)}
                  >
                    {opt.label}
                  </Button>
                ))}
              </div>
            </div>
          </div>
        </div>
      </section>

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading && !data ? (
        <LoadingState label="Loading community impact metrics..." />
      ) : data ? (
        <>
          <section aria-label="Headline community impact metrics" className="analytics-metric-grid">
            <ImpactMetricTile
              label="Active verified members"
              value={data.headline.active_community_members}
              subtitle={`${data.headline.total_community_members} active community members`}
            />
            <ImpactMetricTile
              label="Unique participants"
              value={data.headline.unique_participants}
              badge={`${data.headline.retention_rate_pct}% repeat`}
              subtitle="Confirmed event attendees & speakers"
            />
            <ImpactMetricTile
              label="Completed events"
              value={data.headline.completed_events}
              badge={`${data.headline.events_per_month}/mo`}
              subtitle={`${data.headline.upcoming_events} upcoming published`}
            />
            <ImpactMetricTile
              label="Knowledge sharing"
              value={`${data.headline.knowledge_sharing_hours}h`}
              subtitle={`${data.headline.participant_learning_hours}h total learning delivered`}
            />
            <ImpactMetricTile
              label="Returning participation"
              value={`${data.headline.retention_rate_pct}%`}
              subtitle="Multi-event participation rate"
            />
            <ImpactMetricTile
              label="Live participation"
              value={totalLiveInteractions}
              subtitle={`${data.headline.total_qa_questions} Q&A · ${data.headline.total_reactions} reactions · ${data.headline.total_poll_votes} votes`}
            />
            <ImpactMetricTile
              label="Session feedback"
              value={
                data.headline.avg_feedback_rating !== null
                  ? `${data.headline.avg_feedback_rating} / 5`
                  : 'Pending'
              }
              subtitle={
                data.headline.avg_feedback_rating !== null
                  ? `${data.headline.feedback_response_count} verified responses`
                  : 'Score appears once response minimum is met'
              }
            />
            <ImpactMetricTile
              label="Open resource library"
              value={data.resources.published_resources_total}
              subtitle={
                data.resources.total_resource_accesses !== null
                  ? `${data.resources.total_resource_accesses} total recorded accesses`
                  : 'Slides, talks, repos & guides'
              }
            />
          </section>

          <Card role="region" aria-labelledby={trendHeadingId}>
            <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2 mb-3">
              <h2 id={trendHeadingId} className="section-title ui-m-0">
                Growth &amp; returning cohorts ({data.granularity})
              </h2>
              <span className="text-xs text-text-muted">
                Lifetime cohort classification across published and completed events
              </span>
            </div>
            <PeriodTrendChart
              title="Community participation growth by period"
              data={timelineData}
              primarySeriesLabel="New participants"
              secondarySeriesLabel="Returning participants"
            />
          </Card>

          <section aria-labelledby={pillarsHeadingId} className="ui-flex ui-flex-col ui-gap-3">
            <h2 id={pillarsHeadingId} className="section-title ui-m-0">
              Community contribution pillars
            </h2>
            <div className="analytics-domain-grid">
              <Card>
                <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                  Speakers &amp; talks
                </h3>
                <p className="ui-m-0 mt-1 text-xs text-text-muted">
                  Practitioners sharing real engineering lessons on stage.
                </p>
                <div className="analytics-stat-pairs">
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Unique speakers</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.speakers.unique_speakers}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Talks delivered</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.speakers.total_talks_delivered}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">First-time speakers</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.speakers.first_time_speakers}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Returning speakers</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.speakers.returning_speakers}
                    </div>
                  </div>
                </div>
              </Card>

              <Card>
                <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                  Volunteer contributors
                </h3>
                <p className="ui-m-0 mt-1 text-xs text-text-muted">
                  Community organizers supporting check-in, stage, and logistics.
                </p>
                <div className="analytics-stat-pairs">
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Unique volunteers</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.volunteers.unique_volunteers}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Completed shifts</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.volunteers.completed_shifts}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Volunteer hours</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.volunteers.volunteer_hours}h
                    </div>
                  </div>
                </div>
              </Card>

              <Card>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                  <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                    Open knowledge resources
                  </h3>
                  <Link to="/resources" className="text-xs font-medium text-text-strong underline">
                    Explore library
                  </Link>
                </div>
                <p className="ui-m-0 mt-1 text-xs text-text-muted">
                  Published slides, video recordings, code repositories, and curated guides.
                </p>
                <div className="analytics-stat-pairs">
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Published slides</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.resources.published_slides}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Recordings</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.resources.published_recordings}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Code repositories</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.resources.published_repositories}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Guides &amp; recaps</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.resources.supplemental_guides}
                    </div>
                  </div>
                </div>
              </Card>

              <Card>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                  <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                    Topic bank fulfillment
                  </h3>
                  <Link to="/topic-bank" className="text-xs font-medium text-text-strong underline">
                    Suggest a topic
                  </Link>
                </div>
                <p className="ui-m-0 mt-1 text-xs text-text-muted">
                  Member-voted talk proposals translated into completed meetup sessions.
                </p>
                <div className="analytics-stat-pairs">
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Topics suggested</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.topics.topics_suggested}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Topics delivered</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.topics.topics_delivered}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Community votes</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.topics.total_votes}
                    </div>
                  </div>
                  <div className="analytics-stat-pair">
                    <div className="text-xs text-text-muted">Fulfillment rate</div>
                    <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                      {data.topics.fulfillment_rate_pct}%
                    </div>
                  </div>
                </div>
              </Card>
            </div>
          </section>

          <div className="analytics-domain-grid">
            <Card role="region" aria-labelledby={seriesHeadingId}>
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-2 mb-3">
                <h2 id={seriesHeadingId} className="section-title ui-m-0">
                  Event series highlights
                </h2>
                <Link to="/series" className="text-xs font-medium text-text-strong underline">
                  All series
                </Link>
              </div>
              {data.series_highlights.length === 0 ? (
                <p className="text-sm text-text-muted">
                  No series highlights recorded for this reporting window yet.
                </p>
              ) : (
                <div
                  tabIndex={0}
                  role="region"
                  aria-labelledby={seriesCaptionId}
                  className="wave5-table-wrapper"
                >
                  <table className="wave5-table wave5-table-stacked">
                    <caption id={seriesCaptionId} className="sr-only">
                      Public community event series highlights
                    </caption>
                    <thead>
                      <tr>
                        <th scope="col">Series</th>
                        <th scope="col">Events</th>
                        <th scope="col">Participants</th>
                        <th scope="col">Talk hours</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.series_highlights.map((series) => (
                        <tr key={series.id}>
                          <th scope="row">
                            <Link
                              to={`/series/${encodeURIComponent(series.slug)}`}
                              className="text-text-strong underline"
                            >
                              {series.title}
                            </Link>
                          </th>
                          <td data-label="Events" className="tabular-nums">
                            {series.events_count}
                          </td>
                          <td data-label="Participants" className="tabular-nums">
                            {series.unique_participants}
                          </td>
                          <td data-label="Talk hours" className="tabular-nums">
                            {series.knowledge_sharing_hours}h
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </Card>

            <Card role="region" aria-labelledby={tagsHeadingId}>
              <h2 id={tagsHeadingId} className="section-title ui-m-0 mb-3">
                Popular technical tracks
              </h2>
              <HorizontalDistributionList
                items={data.top_tags.map((tag) => ({
                  label: `#${tag.tag}`,
                  count: tag.events_count,
                  secondaryText: `${tag.unique_participants} participants`,
                }))}
                valueSuffix=" events"
                emptyMessage="Tags appear here once two or more eligible events share a topic track."
              />
            </Card>
          </div>
        </>
      ) : null}
    </div>
  );
}
