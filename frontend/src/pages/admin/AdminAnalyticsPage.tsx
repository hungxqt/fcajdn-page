import { useCallback, useEffect, useId, useState } from 'react';
import { BarChart3, Download } from 'lucide-react';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import {
  downloadAdminAnalyticsCsv,
  getAdminAnalyticsOverview,
  listAdminSeries,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AdminAnalyticsOverviewView, EventSeriesView } from '../../types/api';

export function AdminAnalyticsPage() {
  useDocumentTitle('Analytics overview');
  const [months, setMonths] = useState(12);
  const [seriesId, setSeriesId] = useState('');
  const [seriesList, setSeriesList] = useState<EventSeriesView[]>([]);
  const [report, setReport] = useState<AdminAnalyticsOverviewView | null>(null);
  const [loading, setLoading] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const cohortCaptionId = useId();
  const seriesCaptionId = useId();

  const loadData = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const [ov, sr] = await Promise.all([
        getAdminAnalyticsOverview({ months, series_id: seriesId || undefined, signal }),
        listAdminSeries(signal).catch(() => ({ data: [] as EventSeriesView[] })),
      ]);
      setReport(ov && typeof ov === 'object' && 'kpis' in ov ? ov : null);
      setSeriesList(Array.isArray(sr?.data) ? sr.data : []);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      setLoading(false);
    }
  }, [months, seriesId]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadData(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadData]);

  const handleExportCsv = async () => {
    if (exporting) return;
    setExporting(true);
    setError(null);
    try {
      await downloadAdminAnalyticsCsv({ months, series_id: seriesId || undefined });
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setExporting(false);
    }
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="Longitudinal analytics"
        description="Cross-event attendance cohorts, retention rates, participation funnel, and formula-safe CSV export."
        actions={
          <Button variant="outline" loading={exporting} onClick={() => void handleExportCsv()}>
            <Download className="size-ext-16" aria-hidden="true" />
            Export overview CSV
          </Button>
        }
      />

      <div className="ui-flex ui-flex-wrap ui-gap-3">
        <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
          <span>Lookback window</span>
          <NativeSelect value={String(months)} onChange={(e) => setMonths(Number(e.target.value))}>
            <option value="6">Last 6 months</option>
            <option value="12">Last 12 months</option>
            <option value="24">Last 24 months</option>
            <option value="36">Last 36 months</option>
          </NativeSelect>
        </label>
        <label className="ui-flex ui-flex-col ui-gap-1 text-xs font-medium text-text-muted">
          <span>Series filter</span>
          <NativeSelect value={seriesId} onChange={(e) => setSeriesId(e.target.value)}>
            <option value="">All series</option>
            {seriesList.map((s) => (
              <option key={s.id} value={s.id}>{s.title}</option>
            ))}
          </NativeSelect>
        </label>
      </div>

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading && !report ? (
        <LoadingState label="Computing cohort analytics..." />
      ) : report ? (
        <>
          <div className="grid grid-cols-2 ui-gap-3 lg:grid-cols-4">
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Total events</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">{report.kpis.total_events}</div>
              <div className="text-xs text-text-subtle">{report.kpis.completed_events} completed</div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Check-in conversion</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">{report.kpis.overall_check_in_rate_pct}%</div>
              <div className="text-xs text-text-subtle tabular-nums">{report.kpis.total_check_ins} / {report.kpis.total_registrations}</div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Repeat attendee retention</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">{report.kpis.retention_rate_pct}%</div>
              <div className="text-xs text-text-subtle tabular-nums">{report.kpis.repeat_attendee_count} returning members</div>
            </ui-card>
            <ui-card variant="muted">
              <div className="text-xs text-text-muted">Feedback &amp; Q&amp;A</div>
              <div className="mt-1 text-2xl font-semibold tabular-nums">
                {report.kpis.avg_feedback_rating !== null ? `${report.kpis.avg_feedback_rating}★` : '—'}
              </div>
              <div className="text-xs text-text-subtle tabular-nums">{report.kpis.total_qa_questions} Q&amp;A questions</div>
            </ui-card>
          </div>

          <Card>
            <h2 className="section-title mb-3 flex items-center gap-2">
              <BarChart3 className="size-5" aria-hidden="true" />
              Monthly attendee cohorts
            </h2>
            <div tabIndex={0} role="region" aria-labelledby={cohortCaptionId} className="wave5-table-wrapper">
              <table className="wave5-table wave5-table-stacked">
                <caption id={cohortCaptionId} className="sr-only">Monthly cohort attendance breakdown</caption>
                <thead>
                  <tr>
                    <th scope="col">Month</th>
                    <th scope="col">Events</th>
                    <th scope="col">Unique attendees</th>
                    <th scope="col">New</th>
                    <th scope="col">Returning</th>
                    <th scope="col">Check-ins</th>
                  </tr>
                </thead>
                <tbody>
                  {report.cohorts.map((row) => (
                    <tr key={row.month}>
                      <th scope="row" className="tabular-nums">{row.month}</th>
                      <td data-label="Events" className="tabular-nums">{row.events_count}</td>
                      <td data-label="Unique attendees" className="tabular-nums">{row.unique_attendees}</td>
                      <td data-label="New" className="tabular-nums">{row.new_attendees}</td>
                      <td data-label="Returning" className="tabular-nums">{row.returning_attendees}</td>
                      <td data-label="Check-ins" className="tabular-nums">{row.check_ins_count}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>

          <Card>
            <h2 className="section-title mb-3">Series performance</h2>
            <div tabIndex={0} role="region" aria-labelledby={seriesCaptionId} className="wave5-table-wrapper">
              <table className="wave5-table wave5-table-stacked">
                <caption id={seriesCaptionId} className="sr-only">Series registration and check-in performance</caption>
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
                  {report.series_breakdown.map((s) => (
                    <tr key={s.id}>
                      <th scope="row">{s.title}</th>
                      <td data-label="Events" className="tabular-nums">{s.events_count}</td>
                      <td data-label="Registered" className="tabular-nums">{s.total_registered}</td>
                      <td data-label="Checked in" className="tabular-nums">{s.total_checked_in}</td>
                      <td data-label="Check-in rate" className="tabular-nums">{s.check_in_rate_pct}%</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
        </>
      ) : null}
    </AdminPage>
  );
}
