import { EventPersonName } from "../../pages/admin/event-detail/EventListRow";
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { ShieldCheck, Trash2, UserPlus } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { SelectField, TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import { PaginatedList } from '../ui/PaginatedList';
import {
  assignAdminEventStaff,
  listAdminEventStaff,
  revokeAdminEventStaff,
} from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateEmail } from '../../lib/validation';
import type {
  AdminEventStaffListResponse,
  AdminEventStaffView,
  EventStaffRole,
} from '../../types/api';

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function staffRoleLabel(role: EventStaffRole): string {
  return role === 'co_organizer' ? 'Co-organizer' : 'Check-in staff';
}

function ineligibleReasonLabel(reason: AdminEventStaffView['ineligible_reason']): string | null {
  switch (reason) {
    case 'user_not_active':
      return 'Account suspended/deactivated';
    case 'email_not_verified':
      return 'Email not verified';
    case 'event_is_draft':
      return 'Event is still draft';
    case 'revoked':
      return 'Assignment revoked';
    case 'event_deleted':
      return 'Event deleted';
    default:
      return null;
  }
}

export function AdminEventStaffTab({ eventId, canAssign = true }: { eventId: string; canAssign?: boolean }) {
  const [statusFilter, setStatusFilter] = useState<'active' | 'revoked' | 'all'>('active');
  const [page, setPage] = useState(1);
  const [result, setResult] = useState<AdminEventStaffListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [identifier, setIdentifier] = useState('');
  const [staffRole, setStaffRole] = useState<EventStaffRole>('check_in_staff');
  const [assignBusy, setAssignBusy] = useState(false);
  const [assignError, setAssignError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [successMsg, setSuccessMsg] = useState<string | null>(null);

  const [revokeTarget, setRevokeTarget] = useState<AdminEventStaffView | null>(null);
  const [revokeBusy, setRevokeBusy] = useState(false);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);

  const loadStaff = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && resultRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await listAdminEventStaff(eventId, {
          status: statusFilter,
          page,
          page_size: 10,
          signal,
        });
        if (!signal?.aborted) {
          setResult(res);
          setLoadError(null);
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
    [eventId, page, statusFilter],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadStaff(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadStaff]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: [`event:${eventId}:staff`],
    onEvent: () => void loadStaff(undefined, true),
    onResync: () => void loadStaff(undefined, true),
  });

  const handleAssign = async (e: FormEvent) => {
    e.preventDefault();
    setAssignError(null);
    setFieldErrors({});
    setSuccessMsg(null);

    const trimmed = identifier.trim();
    if (!trimmed) {
      setFieldErrors({ email: 'Enter the member’s email address.' });
      return;
    }

    const isUuid = UUID_RE.test(trimmed);
    if (!isUuid) {
      const emailErr = validateEmail(trimmed);
      if (emailErr) {
        setFieldErrors({ email: emailErr });
        return;
      }
    }

    setAssignBusy(true);
    try {
      const assigned = await assignAdminEventStaff(
        eventId,
        isUuid
          ? { user_id: trimmed, staff_role: staffRole }
          : { email: trimmed, staff_role: staffRole },
      );
      setIdentifier('');
      setSuccessMsg(
        `Assigned ${assigned.user.name} as ${staffRoleLabel(assigned.staff_role)}.`,
      );
      await loadStaff();
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setAssignError(getFriendlyErrorMessage(err));
    } finally {
      setAssignBusy(false);
    }
  };

  const confirmRevoke = async () => {
    if (!revokeTarget) return;
    setRevokeBusy(true);
    setAssignError(null);
    setSuccessMsg(null);
    try {
      await revokeAdminEventStaff(eventId, revokeTarget.id);
      setSuccessMsg(`Revoked staff access for ${revokeTarget.user.name}.`);
      setRevokeTarget(null);
      await loadStaff();
    } catch (err) {
      setRevokeTarget(null);
      setAssignError(getFriendlyErrorMessage(err));
    } finally {
      setRevokeBusy(false);
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      {canAssign ? <Card compact>
        <h2 className="section-title">Assign scoped event staff</h2>
        <p className="text-sm text-text-muted">
          Grant verified members scoped <strong>Check-in staff</strong> (gate verification and offline
          pack access) or <strong>Co-organizer</strong> (gate check-in plus attendee/speaker reviews and
          event recap management) permissions for this event only.
        </p>

        <form className="ui-mt-4 grid grid-cols-1 items-end gap-4 md:grid-cols-12" onSubmit={handleAssign} noValidate>
          <div className="md:col-span-6">
            <TextInput
              id="staff-identifier"
              label="Member email"
              required
              placeholder="staff@example.com"
              value={identifier}
              onChange={(e) => {
                setIdentifier(e.target.value);
                if (fieldErrors.email) setFieldErrors({});
              }}
              error={fieldErrors.email ?? fieldErrors.target}
            />
          </div>
          <div className="md:col-span-4">
            <SelectField
              id="staff-role-select"
              label="Staff role"
              value={staffRole}
              onChange={(e) => setStaffRole(e.target.value as EventStaffRole)}
              error={fieldErrors.staff_role}
            >
              <option value="check_in_staff">Check-in staff</option>
              <option value="co_organizer">Co-organizer</option>
            </SelectField>
          </div>
          <div className="md:col-span-2">
            <Button type="submit" className="w-full" loading={assignBusy}>
              <UserPlus className="size-4" aria-hidden="true" />
              Assign
            </Button>
          </div>
        </form>
      </Card> : <p className="ui-m-0 text-sm text-text-muted">Staff assignment is closed for this event.</p>}

      {assignError ? <Alert tone="destructive">{assignError}</Alert> : null}
      {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

      <Card compact className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h2 className="section-title ui-m-0">Event staff roster</h2>
            {result?.summary ? (
              <>
                <Badge tone="ink" className="tabular-nums">
                  {result.summary.active_check_in_staff} check-in
                </Badge>
                <Badge tone="neutral" className="tabular-nums">
                  {result.summary.active_co_organizers} co-organizers
                </Badge>
                <Badge tone="outline" className="tabular-nums">
                  {result.summary.revoked} revoked
                </Badge>
              </>
            ) : null}
          </div>
          <NativeSelect
            aria-label="Filter staff assignments by status"
            value={statusFilter}
            onChange={(e) => {
              setStatusFilter(e.target.value as 'active' | 'revoked' | 'all');
              setPage(1);
            }}
          >
            <option value="active">Active assignments</option>
            <option value="revoked">Revoked</option>
            <option value="all">All assignments</option>
          </NativeSelect>
        </div>

        {loading && !result ? (
          <LoadingState label="Loading event staff..." />
        ) : loadError ? (
          <Alert
            tone="destructive"
            action={
              <Button size="sm" variant="secondary" onClick={() => void loadStaff()}>
                Try again
              </Button>
            }
          >
            {loadError}
          </Alert>
        ) : !result || result.data.length === 0 ? (
          <EmptyState
            title="No staff assignments in this view"
            description={canAssign ? "Assign a verified member above to grant scoped permissions for this event." : undefined}
          />
        ) : (
          <div className="ui-flex ui-flex-col ui-gap-3">
            <PaginatedList meta={result.meta} onPageChange={setPage}>
              {result.data.map((item) => {
                const reasonText = ineligibleReasonLabel(item.ineligible_reason);
                return (
                  <div
                    key={item.id}
                    className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2 rounded-md border border-solid border-border-hairline p-2.5"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                        <strong className="min-w-0 text-text-strong"><EventPersonName id={item.user.id} name={item.user.name} /></strong>
                        <Badge tone={item.status === 'active' ? 'ink' : 'outline'}>
                          <ShieldCheck className="size-3.5" aria-hidden="true" />
                          {staffRoleLabel(item.staff_role)}
                        </Badge>
                        <Badge tone={item.status === 'active' ? 'neutral' : 'outline'}>
                          {item.status === 'active' ? 'Active' : 'Revoked'}
                        </Badge>
                        {reasonText && !item.is_currently_eligible ? (
                          <Badge tone="outline">{reasonText}</Badge>
                        ) : null}
                      </div>
                      <div className="truncate text-xs text-text-muted" title={item.user.email}>{item.user.email}</div>
                      <details className="text-xs text-text-muted">
                        <summary className="min-h-control-sm cursor-pointer py-2">Assignment history</summary>
                        <div>Granted by <EventPersonName id={item.granted_by.id} name={item.granted_by.name} />{formatEventDateTime(item.created_at)}</div>
                        {item.revoked_at && item.revoked_by ? (
                          <div>Revoked by <EventPersonName id={item.revoked_by.id} name={item.revoked_by.name} />{formatEventDateTime(item.revoked_at)}</div>
                        ) : null}
                      </details>
                    </div>
                    {item.status === 'active' ? (
                      <Button
                        size="sm"
                        variant="destructive-outline"
                        onClick={() => setRevokeTarget(item)}
                      >
                        <Trash2 className="size-4" aria-hidden="true" />
                        Revoke access
                      </Button>
                    ) : null}
                  </div>
                );
              })}
            </PaginatedList>
          </div>
        )}
      </Card>

      <Modal
        open={Boolean(revokeTarget)}
        title="Revoke event staff access?"
        onClose={() => !revokeBusy && setRevokeTarget(null)}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={revokeBusy}
              onClick={() => setRevokeTarget(null)}
            >
              Cancel
            </Button>
            <Button
              type="button"
              variant="destructive"
              loading={revokeBusy}
              onClick={() => void confirmRevoke()}
            >
              Confirm revoke
            </Button>
          </>
        }
      >
        <p className="ui-m-0 text-sm text-text-muted">
          <strong>{revokeTarget?.user.name}</strong> ({revokeTarget?.user.email}) will immediately
          lose scoped {revokeTarget ? staffRoleLabel(revokeTarget.staff_role).toLowerCase() : ''}{' '}
          permissions for this event.
        </p>
      </Modal>
    </div>
  );
}
