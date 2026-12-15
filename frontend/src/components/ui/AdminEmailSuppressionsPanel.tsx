import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { ShieldOff } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from './Alert';
import { AdminFilterBar, AdminFilterField, AdminMobileCard, AdminTableRegion } from '../admin/AdminPage';
import { useAdminMobileLayout } from '../admin/useAdminMobileLayout';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { TextInput } from '../ui/FormFields';
import { Input } from '../ui/Input';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import { PaginatedList } from '../ui/PaginatedList';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '../ui/shadcn/table';
import { liftAdminEmailSuppression, listAdminEmailSuppressions } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateLiftSuppressionReason } from '../../lib/validation';
import type { EmailSuppressionListResponse, EmailSuppressionView } from '../../types/api';

function suppressionReasonLabel(reason: EmailSuppressionView['reason']): string {
  switch (reason) {
    case 'hard_bounce':
      return 'Hard bounce';
    case 'complaint':
      return 'Spam complaint';
    case 'manual_admin':
      return 'Manual suppression';
  }
}

function suppressionSourceLabel(source: EmailSuppressionView['source']): string {
  switch (source) {
    case 'smtp_5xx':
      return 'SMTP 5xx';
    case 'webhook':
      return 'Provider webhook';
    case 'admin':
      return 'Admin';
  }
}

export function AdminEmailSuppressionsPanel({
  onSummaryChange,
}: {
  onSummaryChange?: (activeTotal: number) => void;
}) {
  const mobile = useAdminMobileLayout();
  const [status, setStatus] = useState<'active' | 'lifted' | 'all'>('active');
  const [reason, setReason] = useState<'all' | 'hard_bounce' | 'complaint' | 'manual_admin'>('all');
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [page, setPage] = useState(1);

  const [result, setResult] = useState<EmailSuppressionListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);

  const [liftTarget, setLiftTarget] = useState<EmailSuppressionView | null>(null);
  const [liftReason, setLiftReason] = useState('');
  const [liftReasonError, setLiftReasonError] = useState<string | null>(null);
  const [liftSubmitError, setLiftSubmitError] = useState<string | null>(null);
  const [lifting, setLifting] = useState(false);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const clean = searchInput.trim();
      setDebouncedQuery(clean.length >= 2 ? clean : '');
      setPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const loadSuppressions = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && resultRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await listAdminEmailSuppressions({
          status,
          reason: reason === 'all' ? undefined : reason,
          q: debouncedQuery || undefined,
          page,
          page_size: 20,
          signal,
        });
        if (!signal?.aborted) {
          setResult(res);
          setLoadError(null);
          onSummaryChange?.(res.summary.active_total);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!signal?.aborted && !skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [debouncedQuery, onSummaryChange, page, reason, status],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSuppressions(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadSuppressions]);

  useEventStream({
    module: 'realtime.announcements',
    topics: ['admin:notifications'],
    onEvent: () => void loadSuppressions(undefined, true),
    onResync: () => void loadSuppressions(undefined, true),
  });

  const openLiftDialog = (row: EmailSuppressionView) => {
    setLiftTarget(row);
    setLiftReason('');
    setLiftReasonError(null);
    setLiftSubmitError(null);
  };

  const handleConfirmLift = async (e: FormEvent) => {
    e.preventDefault();
    if (!liftTarget) return;

    const validationErr = validateLiftSuppressionReason(liftReason);
    if (validationErr) {
      setLiftReasonError(validationErr);
      document.getElementById('lift-suppression-reason')?.focus();
      return;
    }

    setLifting(true);
    setLiftReasonError(null);
    setLiftSubmitError(null);
    try {
      const updated = await liftAdminEmailSuppression(liftTarget.id, {
        lift_reason: liftReason.trim(),
      });
      setActionMsg(`Lifted suppression for ${updated.email}.`);
      setLiftTarget(null);
      await loadSuppressions();
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.lift_reason) {
        setLiftReasonError(fields.lift_reason);
      } else {
        setLiftSubmitError(getFriendlyErrorMessage(err));
      }
    } finally {
      setLifting(false);
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <AdminFilterBar>
        <AdminFilterField label="Email search" htmlFor="suppression-search">
          <Input
            id="suppression-search"
            type="search"
            placeholder="Filter by email..."
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Status" htmlFor="suppression-status">
          <NativeSelect
            id="suppression-status"
            value={status}
            onChange={(e) => {
              setStatus(e.target.value as 'active' | 'lifted' | 'all');
              setPage(1);
            }}
          >
            <option value="active">Active ({result?.summary.active_total ?? 0})</option>
            <option value="lifted">Lifted</option>
            <option value="all">All suppressions</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Reason" htmlFor="suppression-reason">
          <NativeSelect
            id="suppression-reason"
            value={reason}
            onChange={(e) => {
              setReason(
                e.target.value as 'all' | 'hard_bounce' | 'complaint' | 'manual_admin',
              );
              setPage(1);
            }}
          >
            <option value="all">All reasons</option>
            <option value="hard_bounce">Hard bounce</option>
            <option value="complaint">Spam complaint</option>
            <option value="manual_admin">Manual suppression</option>
          </NativeSelect>
        </AdminFilterField>
      </AdminFilterBar>

      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}

      {loadError ? (
        <Alert
          tone="destructive"
          title="Could not load email suppressions"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadSuppressions()}>
              Try again
            </Button>
          }
        >
          {loadError}
        </Alert>
      ) : loading && !result ? (
        <LoadingState label="Loading suppressed addresses..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="No suppressed addresses"
          description="Addresses blocked after hard bounces or complaints appear here."
        />
      ) : (
        <PaginatedList meta={result.meta} onPageChange={setPage}>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {result.data.map((row) => (
                <AdminMobileCard
                  key={row.id}
                  title={row.email}
                  subtitle={`${suppressionReasonLabel(row.reason)} · ${suppressionSourceLabel(row.source)}`}
                  status={
                    <Badge tone={row.active ? 'destructive' : 'outline'}>
                      {row.active ? 'Suppressed' : 'Lifted'}
                    </Badge>
                  }
                  details={
                    <div className="ui-flex-col ui-gap-1 text-xs">
                      {row.diagnostic_code ? (
                        <div>Diagnostic: {row.diagnostic_code}</div>
                      ) : null}
                      <div>Suppressed: {formatEventDateTime(row.suppressed_at)}</div>
                      {!row.active && row.lift_reason ? (
                        <div>
                          Lift note ({row.lifted_by?.name ?? 'Admin'}): {row.lift_reason}
                        </div>
                      ) : null}
                    </div>
                  }
                  actions={
                    row.active ? (
                      <Button size="lg" variant="outline" onClick={() => openLiftDialog(row)}>
                        <ShieldOff className="size-4" aria-hidden="true" />
                        Lift
                      </Button>
                    ) : undefined
                  }
                />
              ))}
            </div>
          ) : (
            <AdminTableRegion label="Suppressed email addresses">
              <Table className="min-w-full">
                <TableHeader>
                  <TableRow>
                    <TableHead>Email</TableHead>
                    <TableHead>Reason</TableHead>
                    <TableHead>Source</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Diagnostic / Lift note</TableHead>
                    <TableHead>Recorded</TableHead>
                    <TableHead>Actions</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {result.data.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell className="whitespace-normal font-medium">
                        {row.email}
                      </TableCell>
                      <TableCell>{suppressionReasonLabel(row.reason)}</TableCell>
                      <TableCell>{suppressionSourceLabel(row.source)}</TableCell>
                      <TableCell>
                        <Badge tone={row.active ? 'destructive' : 'outline'}>
                          {row.active ? 'Active' : 'Lifted'}
                        </Badge>
                      </TableCell>
                      <TableCell className="whitespace-normal text-xs">
                        {row.diagnostic_code ? <div>{row.diagnostic_code}</div> : null}
                        {!row.active && row.lift_reason ? (
                          <div className="text-text-muted">
                            Lifted by {row.lifted_by?.name ?? 'Admin'}: {row.lift_reason}
                          </div>
                        ) : !row.diagnostic_code ? (
                          '—'
                        ) : null}
                      </TableCell>
                      <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                        {formatEventDateTime(row.lifted_at ?? row.suppressed_at)}
                      </TableCell>
                      <TableCell>
                        {row.active ? (
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() => openLiftDialog(row)}
                          >
                            <ShieldOff className="size-4" aria-hidden="true" />
                            Lift
                          </Button>
                        ) : (
                          '—'
                        )}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          )}
        </PaginatedList>
      )}

      <Modal
        open={Boolean(liftTarget)}
        title="Lift email suppression?"
        onClose={() => !lifting && setLiftTarget(null)}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={lifting}
              onClick={() => setLiftTarget(null)}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="lift-suppression-form"
              variant="primary"
              loading={lifting}
            >
              Confirm lift
            </Button>
          </>
        }
      >
        <form id="lift-suppression-form" className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleConfirmLift} noValidate>
          <p className="ui-m-0 text-sm text-text-muted">
            Allow future emails to <strong>{liftTarget?.email}</strong> again. Confirm you resolved
            the bounce or complaint before re-enabling delivery.
          </p>
          {liftSubmitError ? <Alert tone="destructive">{liftSubmitError}</Alert> : null}
          <TextInput
            autoFocus
            id="lift-suppression-reason"
            label="Reason for lifting suppression"
            required
            maxLength={500}
            placeholder="e.g. User mailbox quota restored and confirmed via support ticket"
            value={liftReason}
            onChange={(e) => {
              setLiftReason(e.target.value);
              if (liftReasonError) setLiftReasonError(null);
            }}
            error={liftReasonError ?? undefined}
          />
        </form>
      </Modal>
    </div>
  );
}
