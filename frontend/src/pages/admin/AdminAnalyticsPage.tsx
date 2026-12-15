import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { Download, ExternalLink, Link2 } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { AttributionFunnelSection } from '../../components/admin/AttributionFunnelSection';
import { ReferralCodesManagerModal } from '../../components/admin/ReferralCodesManagerModal';
import { HorizontalDistributionList } from '../../components/analytics/HorizontalDistributionList';
import { ImpactMetricTile } from '../../components/analytics/ImpactMetricTile';
import { PeriodTrendChart } from '../../components/analytics/PeriodTrendChart';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import {
  apiFetch,
  downloadAdminAnalyticsCsv,
  getAdminAnalyticsOverview,
  listAdminSeries,
  type ReportingGranularity,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminAnalyticsOverviewView,
  AdminEventSummaryView,
  EventSeriesView,
  ListResponse,
} from '../../types/api';

const PAGE_SIZE = 10;

type WindowSelectValue = '6' | '12' | '24' | '60' | 'all';

export function AdminAnalyticsPage() {
  useDocumentTitle('Analytics overview');
  const [windowValue, setWindowValue] = useState<WindowSelectValue>('12');
  const [granularity, setGranularity] = useState<ReportingGranularity>('monthly');
  const [seriesId, setSeriesId] = useState('');
  const [seriesPage, setSeriesPage] = useState(1);
  const [cohortPage, setCohortPage] = useState(1);
  const [seriesList, setSeriesList] = useState<EventSeriesView[]>([]);
  const [availableEvents, setAvailableEvents] = useState<Array<{ id: string; title: string }>>([]);
  const [report, setReport] = useState<AdminAnalyticsOverviewView | null>(null);
  const [loading, setLoading] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [codesModalOpen, setCodesModalOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const reportRef = useRef(report);
  useEffect(() => {
    reportRef.current = report;
  }, [report]);

  const cohortHeadingId = useId();
  const trendHeadingId = useId();
  const seriesHeadingId = useId();
  const cohortCaptionId = useId();
  const seriesCaptionId = useId();
  const tagsHeadingId = useId();
  const channelsCaptionId = useId();

  const isAllTime = windowValue === 'all';
  const monthsParam = isAllTime ? undefined : Number(windowValue);

  const loadData = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && reportRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const [ov, sr, ev] = await Promise.all([
        getAdminAnalyticsOverview({
          months: monthsParam,
          all_time: isAllTime,
          granularity,
          series_id: seriesId || undefined,
          signal,
        }),
        listAdminSeries(signal).catch(() => ({ data: [] as EventSeriesView[] })),
        apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events?page=1&page_size=25', {
          signal,
        }).catch(() => ({ data: [] as AdminEventSummaryView[] })),
      ]);
      if (signal?.aborted) return;
      setReport(ov && typeof ov === 'object' && 'kpis' in ov ? ov : null);
      setSeriesList(Array.isArray(sr?.data) ? sr.data : []);
      setAvailableEvents(
        Array.isArray(ev?.data) ? ev.data.map((item) => ({ id: item.id, title: item.title })) : [],
      );
      setError(null);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [monthsParam, isAllTime, granularity, seriesId]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadData(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadData]);

  useEventStream({
    module: 'realtime.analytics',
    topics: ['admin:analytics'],
    onEvent: () => void loadData(undefined, true),
    onResync: () => void loadData(undefined, true),
  });

  const handleExportCsv = async () => {
    if (exporting) return;
    setExporting(true);
    setError(null);
    try {
      await downloadAdminAnalyticsCsv({
        months: monthsParam,
        all_time: isAllTime,
        granularity,
        series_id: seriesId || undefined,
      });
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setExporting(false);
    }
  };

  const seriesRows =
    report?.series_breakdown.slice((seriesPage - 1) * PAGE_SIZE, seriesPage * PAGE_SIZE) ?? [];
  const cohortRows =
    report?.cohorts.slice((cohortPage - 1) * PAGE_SIZE, cohortPage * PAGE_SIZE) ?? [];

  const trendData =
    report?.cohorts.map((c) => ({
      periodKey: c.period_key || c.month,
      eventsCount: c.events_count,
      uniqueParticipants: c.unique_attendees,
      newParticipants: c.new_attendees,
      returningParticipants: c.returning_attendees,
      knowledgeSharingHours: c.knowledge_sharing_hours,
    })) ?? [];

  return (
    <AdminPage>
      <AdminPageHeader
        title="Longitudinal analytics"
        description="Cross-event attendance cohorts, lifetime retention rates, operational friction, cross-domain impact, and formula-safe CSV export."
        actions={
          <div className="ui-flex ui-flex-wrap ui-gap-2">
            <Link
              to="/impact"
              className="ui-inline-flex min-h-control-lg ui-items-center ui-gap-1 rounded-lg border border-solid border-border-default bg-surface-base px-3 ui-text-sm font-medium text-text-strong hover:bg-surface-muted"
            >
              <ExternalLink className="size-ext-16" aria-hidden="true" />
              Public impact page
            </Link>
            <Button variant="outline" onClick={() => setCodesModalOpen(true)}>
              <Link2 className="size-ext-16" aria-hidden="true" />
              Referral codes
            </Button>
            <Button variant="outline" loading={exporting} onClick={() => void handleExportCsv()}>
              <Download className="size-ext-16" aria-hidden="true" />
              Export overview CSV
            </Button>
          </div>
        }
      />

      <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-3">
        <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
          <span>Lookback window</span>
          <NativeSelect
            value={windowValue}
            onChange={(e) => {
              setWindowValue(e.target.value as WindowSelectValue);
              setSeriesPage(1);
              setCohortPage(1);
            }}
          >
            <option value="6">Last 6 months</option>
            <option value="12">Last 12 months</option>
            <option value="24">Last 24 months</option>
            <option value="60">Last 60 months</option>
            <option value="all">All time</option>
          </NativeSelect>
        </label>

        <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
          <span>Granularity</span>
          <NativeSelect
            value={granularity}
            onChange={(e) => {
              setGranularity(e.target.value as ReportingGranularity);
              setCohortPage(1);
            }}
          >
            <option value="monthly">Monthly</option>
            <option value="quarterly">Quarterly</option>
            <option value="yearly">Yearly</option>
          </NativeSelect>
        </label>

        <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
          <span>Series filter</span>
          <NativeSelect
            value={seriesId}
            onChange={(e) => {
              setSeriesId(e.target.value);
              setSeriesPage(1);
              setCohortPage(1);
            }}
          >
            <option value="">All series</option>
            {seriesList.map((s) => (
              <option key={s.id} value={s.id}>
                {s.title}
              </option>
            ))}
          </NativeSelect>
        </label>

        {report ? (
          <div className="analytics-pill-row pb-1">
            <span className="analytics-meta-pill">Timezone: {report.timezone}</span>
            <span className="analytics-meta-pill">Rollup: {report.granularity}</span>
          </div>
        ) : null}
      </div>

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading && !report ? (
        <LoadingState label="Computing cohort analytics..." />
      ) : report ? (
        <>
          <div className="analytics-metric-grid">
            <ImpactMetricTile
              tone="muted"
              label="Eligible events"
              value={report.kpis.total_events}
              badge={`${report.kpis.events_per_month}/mo`}
              subtitle={`${report.kpis.completed_events} completed · ${report.kpis.published_events} published · ${report.kpis.draft_events} draft · ${report.kpis.cancelled_events} cancelled`}
            />
            <ImpactMetricTile
              tone="muted"
              label="Check-in conversion"
              value={`${report.kpis.overall_check_in_rate_pct}%`}
              badge={`${report.kpis.tracked_conversion_rate_pct}% tracked`}
              subtitle={`${report.kpis.total_check_ins} / ${report.kpis.total_registrations} (${report.kpis.tracked_events_count} tracked events)`}
            />
            <ImpactMetricTile
              tone="muted"
              label="Repeat & lifetime return"
              value={`${report.kpis.retention_rate_pct}%`}
              badge={`${report.kpis.lifetime_return_rate_pct}% lifetime`}
              subtitle={`${report.kpis.repeat_attendee_count} window repeat · ${report.kpis.unique_participants} unique`}
            />
            <ImpactMetricTile
              tone="muted"
              label="Members & feedback"
              value={
                report.kpis.avg_feedback_rating !== null
                  ? `${report.kpis.avg_feedback_rating}★`
                  : '—'
              }
              badge={`${report.kpis.active_community_members} verified`}
              subtitle={`${report.kpis.total_qa_questions} Q&A · ${report.engagement.total_feedback_responses} ratings`}
            />
            <ImpactMetricTile
              tone="muted"
              label="Knowledge & learning"
              value={`${report.kpis.knowledge_sharing_hours}h`}
              subtitle={`${report.kpis.participant_learning_hours}h learner-hours`}
            />
            <ImpactMetricTile
              tone="muted"
              label="No-show rate"
              value={`${report.kpis.no_show_rate_pct}%`}
              subtitle={`${report.ops_friction.no_show_count} tracked no-shows`}
            />
            <ImpactMetricTile
              tone="muted"
              label="RSVP reconfirmation"
              value={`${report.kpis.reconfirmation_confirmed_rate_pct}%`}
              subtitle={`${report.kpis.seats_released_via_reconfirmation} seats released`}
            />
            <ImpactMetricTile
              tone="muted"
              label="Approval latency (p50)"
              value={
                report.ops_friction.median_approval_latency_hours !== null
                  ? `${report.ops_friction.median_approval_latency_hours}h`
                  : '—'
              }
              subtitle={`${report.ops_friction.pending_applications_count} pending applications`}
            />
          </div>

          <Card role="region" aria-labelledby={trendHeadingId}>
            <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2 mb-3">
              <h2 id={trendHeadingId} className="section-title ui-m-0">
                Attendee cohort trend ({report.granularity})
              </h2>
              <span className="text-xs text-text-muted">
                Cohort classification uses full lifetime first participation
              </span>
            </div>

            <PeriodTrendChart
              title="Organizer period attendee cohort trend"
              data={trendData}
              primarySeriesLabel="New attendees"
              secondarySeriesLabel="Returning attendees"
            />
          </Card>

          <Card role="region" aria-labelledby={cohortHeadingId}>
            <details>
              <summary id={cohortHeadingId} className="section-title min-h-8 cursor-pointer">
                {report.granularity === 'quarterly'
                  ? 'Quarterly attendee cohorts'
                  : report.granularity === 'yearly'
                    ? 'Yearly attendee cohorts'
                    : 'Monthly attendee cohorts'}
              </summary>

              <PaginatedList
                meta={{
                  page: cohortPage,
                  page_size: PAGE_SIZE,
                  total_pages: Math.ceil(report.cohorts.length / PAGE_SIZE),
                  total_items: report.cohorts.length,
                }}
                onPageChange={setCohortPage}
              >
                <div
                  tabIndex={0}
                  role="region"
                  aria-labelledby={cohortCaptionId}
                  className="wave5-table-wrapper mt-3"
                >
                  <table className="wave5-table wave5-table-stacked">
                    <caption id={cohortCaptionId} className="sr-only">
                      Attendee cohort breakdown by period
                    </caption>
                    <thead>
                      <tr>
                        <th scope="col">Period</th>
                        <th scope="col">Events</th>
                        <th scope="col">Unique attendees</th>
                        <th scope="col">New</th>
                        <th scope="col">Returning</th>
                        <th scope="col">Check-ins</th>
                        <th scope="col">Talk hours</th>
                      </tr>
                    </thead>
                    <tbody>
                      {cohortRows.map((row) => (
                        <tr key={row.period_key || row.month}>
                          <th scope="row" className="tabular-nums">
                            {row.period_key || row.month}
                          </th>
                          <td data-label="Events" className="tabular-nums">
                            {row.events_count}
                          </td>
                          <td data-label="Unique attendees" className="tabular-nums">
                            {row.unique_attendees}
                          </td>
                          <td data-label="New" className="tabular-nums">
                            {row.new_attendees}
                          </td>
                          <td data-label="Returning" className="tabular-nums">
                            {row.returning_attendees}
                          </td>
                          <td data-label="Check-ins" className="tabular-nums">
                            {row.check_ins_count}
                          </td>
                          <td data-label="Talk hours" className="tabular-nums">
                            {row.knowledge_sharing_hours.toFixed(1)}h
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </PaginatedList>
            </details>
          </Card>

          <div className="analytics-domain-grid">
            <Card>
              <h2 className="section-title ui-m-0">Speakers &amp; CFP pipeline</h2>
              <div className="analytics-stat-pairs">
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Submissions</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.speakers.total_submissions}
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Approval rate</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.speakers.approval_rate_pct}%
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">First-time / Repeat</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.speakers.first_time_speakers} / {report.speakers.repeat_speakers}
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Co-speakers / Assets</div>
                  <div className="mt-1 font-mono text-sm font-semibold text-text-strong tabular-nums">
                    {report.speakers.co_speakers_approved} co · {report.speakers.submissions_with_slides} slides ·{' '}
                    {report.speakers.submissions_with_recording} rec · {report.speakers.submissions_with_repo} repo
                  </div>
                </div>
              </div>
            </Card>

            <Card>
              <h2 className="section-title ui-m-0">Volunteers &amp; operational friction</h2>
              <div className="analytics-stat-pairs">
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Volunteer shifts</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.volunteers.completed_assignments} / {report.volunteers.approved_assignments}
                  </div>
                  <div className="text-xs text-text-muted tabular-nums">
                    {report.volunteers.volunteer_hours}h · {report.volunteers.role_fill_rate_pct}% fill
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Queue &amp; cancellations</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.ops_friction.pending_applications_count} pending
                  </div>
                  <div className="text-xs text-text-muted tabular-nums">
                    {report.ops_friction.rejected_applications_count} rejected ·{' '}
                    {report.ops_friction.cancelled_registrations_count} cancelled
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Reconfirmation lifecycle</div>
                  <div className="mt-1 font-mono text-sm font-semibold text-text-strong tabular-nums">
                    {report.ops_friction.reconfirmation_confirmed_count} confirmed /{' '}
                    {report.ops_friction.reconfirmation_requested_count} asked
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Attendance enforcement</div>
                  <div className="mt-1">
                    <Link
                      to="/admin/participation-tracking"
                      className="text-sm font-medium text-text-strong underline"
                    >
                      Open participation tracking
                    </Link>
                  </div>
                </div>
              </div>
            </Card>

            <Card>
              <h2 className="section-title ui-m-0">Resources &amp; library health</h2>
              <div className="analytics-stat-pairs mb-3">
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Federated / Curated</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.resources.total_federated_resources} / {report.resources.published_curated_resources}
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Accesses (Curated / Broken)</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.resources.total_resource_accesses}
                  </div>
                  <div className="text-xs text-text-muted tabular-nums">
                    {report.resources.broken_resources} broken flagged
                  </div>
                </div>
              </div>
              <HorizontalDistributionList
                items={report.resources.top_categories.map((b) => ({
                  label: b.label,
                  count: b.count,
                }))}
                emptyMessage="No published resource category counts yet."
              />
            </Card>

            <Card>
              <h2 className="section-title ui-m-0">Topic bank &amp; live engagement</h2>
              <div className="analytics-stat-pairs">
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Topic requests</div>
                  <div className="mt-1 font-mono text-lg font-semibold text-text-strong tabular-nums">
                    {report.topics.delivered_requests} / {report.topics.total_requests} delivered
                  </div>
                  <div className="text-xs text-text-muted tabular-nums">
                    {report.topics.total_votes} votes ({report.topics.unique_voters} voters)
                  </div>
                </div>
                <div className="analytics-stat-pair">
                  <div className="text-xs text-text-muted">Q&amp;A / Polls / Photos</div>
                  <div className="mt-1 font-mono text-sm font-semibold text-text-strong tabular-nums">
                    {report.engagement.answered_qa_questions}/{report.engagement.total_qa_questions} Q&amp;A ·{' '}
                    {report.engagement.total_poll_votes} poll votes · {report.engagement.total_photos} photos
                  </div>
                </div>
              </div>
              {report.topics.top_topics.length > 0 ? (
                <ul className="mt-3 list-none p-0 ui-flex ui-flex-col ui-gap-1 text-xs text-text-muted">
                  {report.topics.top_topics.slice(0, 5).map((topic) => (
                    <li key={topic.title} className="ui-flex ui-justify-between ui-gap-2">
                      <span className="truncate font-medium text-text-strong">{topic.title}</span>
                      <span className="shrink-0 font-mono tabular-nums">
                        {topic.votes_count} votes · {topic.is_delivered ? 'delivered' : topic.status}
                      </span>
                    </li>
                  ))}
                </ul>
              ) : null}
            </Card>
          </div>

          <div className="analytics-domain-grid">
            <Card role="region" aria-labelledby={seriesHeadingId}>
              <h2 id={seriesHeadingId} className="section-title mb-3">
                Series performance
              </h2>
              <PaginatedList
                meta={{
                  page: seriesPage,
                  page_size: PAGE_SIZE,
                  total_pages: Math.ceil(report.series_breakdown.length / PAGE_SIZE),
                  total_items: report.series_breakdown.length,
                }}
                onPageChange={setSeriesPage}
              >
                <div
                  tabIndex={0}
                  role="region"
                  aria-labelledby={seriesCaptionId}
                  className="wave5-table-wrapper"
                >
                  <table className="wave5-table wave5-table-stacked">
                    <caption id={seriesCaptionId} className="sr-only">
                      Series registration and check-in performance
                    </caption>
                    <thead>
                      <tr>
                        <th scope="col">Series</th>
                        <th scope="col">Events</th>
                        <th scope="col">Registered</th>
                        <th scope="col">Checked in</th>
                        <th scope="col">Check-in rate</th>
                      </tr>
                    </thead>
                    <tbody>
                      {seriesRows.map((s) => (
                        <tr key={s.id}>
                          <th scope="row">{s.title}</th>
                          <td data-label="Events" className="tabular-nums">
                            {s.events_count}
                          </td>
                          <td data-label="Registered" className="tabular-nums">
                            {s.total_registered}
                          </td>
                          <td data-label="Checked in" className="tabular-nums">
                            {s.total_checked_in}
                          </td>
                          <td data-label="Check-in rate" className="tabular-nums">
                            {s.check_in_rate_pct}%
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </PaginatedList>
            </Card>

            <Card role="region" aria-labelledby={tagsHeadingId}>
              <h2 id={tagsHeadingId} className="section-title mb-3">
                Topic tags breakdown
              </h2>
              <HorizontalDistributionList
                items={report.topic_tags_breakdown.map((t) => ({
                  label: `#${t.tag}`,
                  count: t.events_count,
                  secondaryText: `${t.total_checked_in}/${t.total_registered} checked in`,
                }))}
                valueSuffix=" events"
                emptyMessage="No tagged events in the selected window."
              />
            </Card>
          </div>

          {report.attribution_channels.length > 0 ? (
            <Card>
              <h2 className="section-title mb-3">Discovery attribution channels</h2>
              <div
                tabIndex={0}
                role="region"
                aria-labelledby={channelsCaptionId}
                className="wave5-table-wrapper"
              >
                <table className="wave5-table wave5-table-stacked">
                  <caption id={channelsCaptionId} className="sr-only">
                    Discovery attribution channel conversion
                  </caption>
                  <thead>
                    <tr>
                      <th scope="col">Channel / Source</th>
                      <th scope="col">Registrations</th>
                      <th scope="col">Checked in</th>
                      <th scope="col">Check-in rate</th>
                      <th scope="col">Share</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.attribution_channels.map((ch) => (
                      <tr key={ch.source}>
                        <th scope="row">{ch.source}</th>
                        <td data-label="Registrations" className="tabular-nums">
                          {ch.registrations_count}
                        </td>
                        <td data-label="Checked in" className="tabular-nums">
                          {ch.check_ins_count}
                        </td>
                        <td data-label="Check-in rate" className="tabular-nums">
                          {ch.check_in_rate_pct}%
                        </td>
                        <td data-label="Share" className="tabular-nums">
                          {ch.share_of_registrations_pct}%
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </Card>
          ) : null}

          {report.attribution_summary ? (
            <AttributionFunnelSection
              attributionSummary={report.attribution_summary}
              onManageReferralCodes={() => setCodesModalOpen(true)}
            />
          ) : null}
        </>
      ) : null}

      <ReferralCodesManagerModal
        open={codesModalOpen}
        onClose={() => setCodesModalOpen(false)}
        availableEvents={availableEvents}
        onCodesChanged={() => void loadData()}
      />
    </AdminPage>
  );
}
