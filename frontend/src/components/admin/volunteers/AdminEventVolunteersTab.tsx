import { useCallback, useEffect, useId, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  CheckCircle2,
  ClipboardCheck,
  Pencil,
  Plus,
  Trash2,
  UserCheck,
  UserX,
} from 'lucide-react';
import { useEventStream } from '../../../hooks/useEventStream';
import { AdminFilterBar, AdminFilterField } from '../AdminPage';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { Card } from '../../ui/Card';
import { Checkbox } from '../../ui/Checkbox';
import { ConfirmDialog } from '../../ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../../ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../../ui/FormFields';
import { Modal } from '../../ui/Modal';
import { NativeSelect } from '../../ui/NativeSelect';
import { PaginatedList } from '../../ui/PaginatedList';
import { StatusPill } from '../../ui/StatusPill';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { formatEventDateTime } from '../../../lib/format';
import {
  archiveAdminEventVolunteerRole,
  batchCompleteAdminVolunteerAssignments,
  completeAdminVolunteerAssignment,
  createAdminEventVolunteerRole,
  listAdminEventVolunteerAssignments,
  listAdminEventVolunteerRoles,
  reviewAdminVolunteerAssignment,
  updateAdminEventVolunteerRole,
} from '../../../lib/volunteersApi';
import { countChars } from '../../../lib/validation';
import type {
  AdminVolunteerAssignmentView,
  AdminVolunteerRoleView,
  ListResponse,
  VolunteerAssignmentStatus,
  VolunteerCompletionOutcome,
  VolunteerReviewDecision,
  VolunteerRoleStatus,
} from '../../../types/api';
import {
  volunteerAssignmentStatusLabel,
  volunteerAssignmentTone,
  volunteerRoleStatusLabel,
  volunteerRoleTone,
} from '../../volunteers/volunteerDisplay';

const TITLE_MAX = 120;
const DESC_MAX = 2000;
const BRIEFING_MAX = 2000;

export interface AdminEventVolunteersTabProps {
  eventId: string;
  eventStatus: string;
  eventStartsAt: string;
  currentUserId?: string;
}

export function AdminEventVolunteersTab({
  eventId,
  eventStatus,
  eventStartsAt,
  currentUserId,
}: AdminEventVolunteersTabProps) {
  const rolesHeadingId = useId();
  const assignmentsHeadingId = useId();
  const roleFormId = useId();
  const roleTitleId = useId();
  const roleDescId = useId();
  const roleCapId = useId();
  const roleOrderId = useId();
  const roleStatusId = useId();
  const filterStatusId = useId();
  const filterRoleId = useId();
  const reviewFormId = useId();
  const reviewBriefingId = useId();

  const [roles, setRoles] = useState<AdminVolunteerRoleView[]>([]);
  const [rolesLoading, setRolesLoading] = useState(true);
  const [rolesError, setRolesError] = useState<string | null>(null);

  const [assignmentsRes, setAssignmentsRes] = useState<
    ListResponse<AdminVolunteerAssignmentView> | null
  >(null);
  const [assignmentsLoading, setAssignmentsLoading] = useState(true);
  const [assignmentsError, setAssignmentsError] = useState<string | null>(null);

  const [statusFilter, setStatusFilter] = useState<VolunteerAssignmentStatus | ''>('');
  const [roleFilter, setRoleFilter] = useState('');
  const [page, setPage] = useState(1);

  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [busyRowId, setBusyRowId] = useState<string | null>(null);
  const [batchBusy, setBatchBusy] = useState(false);

  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  // Role modal (create or edit)
  const [roleModalOpen, setRoleModalOpen] = useState(false);
  const [editingRole, setEditingRole] = useState<AdminVolunteerRoleView | null>(null);
  const [roleTitle, setRoleTitle] = useState('');
  const [roleDesc, setRoleDesc] = useState('');
  const [roleCapacity, setRoleCapacity] = useState('5');
  const [roleOrder, setRoleOrder] = useState('0');
  const [roleStatus, setRoleStatus] = useState<VolunteerRoleStatus>('open');
  const [roleFieldErrors, setRoleFieldErrors] = useState<Record<string, string>>({});
  const [roleFormError, setRoleFormError] = useState<string | null>(null);
  const [roleSaving, setRoleSaving] = useState(false);

  // Archive role confirm
  const [archiveTarget, setArchiveTarget] = useState<AdminVolunteerRoleView | null>(null);
  const [archiving, setArchiving] = useState(false);

  // Review modal
  const [reviewTarget, setReviewTarget] = useState<AdminVolunteerAssignmentView | null>(null);
  const [reviewDecision, setReviewDecision] = useState<VolunteerReviewDecision>('approve');
  const [reviewBriefing, setReviewBriefing] = useState('');
  const [reviewBriefingError, setReviewBriefingError] = useState<string | undefined>(undefined);
  const [reviewError, setReviewError] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const rolesLoadedRef = useRef(false);
  const assignmentsRef = useRef(assignmentsRes);
  useEffect(() => {
    assignmentsRef.current = assignmentsRes;
  }, [assignmentsRes]);

  const loadRoles = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && rolesLoadedRef.current;
      if (!skipSpinner) {
        setRolesLoading(true);
        setRolesError(null);
      }
      try {
        const res = await listAdminEventVolunteerRoles(eventId, signal);
        if (!signal?.aborted) {
          setRoles(Array.isArray(res?.data) ? res.data : []);
          setRolesError(null);
          rolesLoadedRef.current = true;
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!signal?.aborted && !skipSpinner) {
          setRolesError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setRolesLoading(false);
        }
      }
    },
    [eventId],
  );

  const loadAssignments = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && assignmentsRef.current !== null;
      if (!skipSpinner) {
        setAssignmentsLoading(true);
        setAssignmentsError(null);
      }
      try {
        const res = await listAdminEventVolunteerAssignments(eventId, {
          status: statusFilter || undefined,
          role_id: roleFilter || undefined,
          page,
          page_size: 20,
          signal,
        });
        if (!signal?.aborted) {
          setAssignmentsRes(res);
          setAssignmentsError(null);
          if (!silent) {
            setSelectedIds([]);
          } else {
            const nextIds = new Set(res.data.map((a) => a.id));
            setSelectedIds((prev) => prev.filter((id) => nextIds.has(id)));
          }
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!signal?.aborted && !skipSpinner) {
          setAssignmentsError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setAssignmentsLoading(false);
        }
      }
    },
    [eventId, page, roleFilter, statusFilter],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadRoles(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadRoles]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAssignments(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAssignments]);

  useEventStream({
    module: 'realtime.volunteers',
    topics: [`event:${eventId}:volunteers`],
    onEvent: () => {
      void loadRoles(undefined, true);
      void loadAssignments(undefined, true);
    },
    onResync: () => {
      void loadRoles(undefined, true);
      void loadAssignments(undefined, true);
    },
  });

  const assignments = useMemo(() => assignmentsRes?.data ?? [], [assignmentsRes]);
  const completableIdsOnPage = useMemo(
    () =>
      assignments
        .filter((a) => a.status === 'approved' && a.applicant.id !== currentUserId)
        .map((a) => a.id),
    [assignments, currentUserId],
  );

  const allCompletableSelected =
    completableIdsOnPage.length > 0 &&
    completableIdsOnPage.every((id) => selectedIds.includes(id));

  const canMutateRoles = eventStatus === 'draft' || eventStatus === 'published';

  const openCreateRole = () => {
    setEditingRole(null);
    setRoleTitle('');
    setRoleDesc('');
    setRoleCapacity('5');
    setRoleOrder(String(roles.length + 1));
    setRoleStatus('open');
    setRoleFieldErrors({});
    setRoleFormError(null);
    setRoleModalOpen(true);
  };

  const openEditRole = (role: AdminVolunteerRoleView) => {
    setEditingRole(role);
    setRoleTitle(role.title);
    setRoleDesc(role.description);
    setRoleCapacity(String(role.capacity));
    setRoleOrder(String(role.display_order));
    setRoleStatus(role.status === 'archived' ? 'open' : role.status);
    setRoleFieldErrors({});
    setRoleFormError(null);
    setRoleModalOpen(true);
  };

  const validateRoleFields = (): Record<string, string> => {
    const errs: Record<string, string> = {};
    const trimmedTitle = roleTitle.trim();
    if (!trimmedTitle) {
      errs.title = 'Enter a volunteer role title.';
    } else if (countChars(trimmedTitle) > TITLE_MAX) {
      errs.title = `Role title must not exceed ${TITLE_MAX} characters.`;
    }
    if (countChars(roleDesc.trim()) > DESC_MAX) {
      errs.description = `Description must not exceed ${DESC_MAX} characters.`;
    }
    const parsedCap = Number(roleCapacity);
    if (!Number.isInteger(parsedCap) || parsedCap < 1 || parsedCap > 500) {
      errs.capacity = 'Capacity must be a whole number between 1 and 500.';
    } else if (editingRole && parsedCap < editingRole.approved_count) {
      errs.capacity = `Capacity cannot be lower than ${editingRole.approved_count} approved volunteers.`;
    }
    const parsedOrder = Number(roleOrder);
    if (!Number.isInteger(parsedOrder) || parsedOrder < 0 || parsedOrder > 10_000) {
      errs.display_order = 'Display order must be between 0 and 10,000.';
    }
    return errs;
  };

  const handleSaveRole = async (e: FormEvent) => {
    e.preventDefault();
    if (roleSaving) return;

    const errs = validateRoleFields();
    setRoleFieldErrors(errs);
    if (Object.keys(errs).length > 0) {
      const order: Array<[string, string]> = [
        ['title', roleTitleId],
        ['description', roleDescId],
        ['capacity', roleCapId],
        ['display_order', roleOrderId],
      ];
      for (const [k, domId] of order) {
        if (errs[k]) {
          document.getElementById(domId)?.focus();
          break;
        }
      }
      return;
    }

    setRoleSaving(true);
    setRoleFormError(null);
    setActionError(null);
    setActionSuccess(null);
    try {
      const parsedCap = Number(roleCapacity);
      const parsedOrder = Number(roleOrder);
      if (editingRole) {
        await updateAdminEventVolunteerRole(eventId, editingRole.id, {
          title: roleTitle.trim(),
          description: roleDesc.trim(),
          capacity: parsedCap,
          display_order: parsedOrder,
          status: roleStatus,
        });
        setActionSuccess(`Updated volunteer role "${roleTitle.trim()}".`);
      } else {
        await createAdminEventVolunteerRole(eventId, {
          title: roleTitle.trim(),
          description: roleDesc.trim() || undefined,
          capacity: parsedCap,
          display_order: parsedOrder,
        });
        setActionSuccess(`Created volunteer role "${roleTitle.trim()}".`);
      }
      setRoleModalOpen(false);
      await loadRoles();
    } catch (err) {
      setRoleFormError(getFriendlyErrorMessage(err));
    } finally {
      setRoleSaving(false);
    }
  };

  const handleConfirmArchive = async () => {
    if (!archiveTarget || archiving) return;
    setArchiving(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      await archiveAdminEventVolunteerRole(eventId, archiveTarget.id);
      setActionSuccess(`Archived volunteer role "${archiveTarget.title}".`);
      setArchiveTarget(null);
      await Promise.all([loadRoles(), loadAssignments()]);
    } catch (err) {
      setArchiveTarget(null);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setArchiving(false);
    }
  };

  const openReviewModal = (
    item: AdminVolunteerAssignmentView,
    defaultDecision: VolunteerReviewDecision,
  ) => {
    setReviewTarget(item);
    setReviewDecision(defaultDecision);
    setReviewBriefing(item.briefing_note ?? '');
    setReviewBriefingError(undefined);
    setReviewError(null);
  };

  const handleReviewSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!reviewTarget || reviewing) return;
    if (countChars(reviewBriefing.trim()) > BRIEFING_MAX) {
      setReviewBriefingError(`Briefing note must not exceed ${BRIEFING_MAX} characters.`);
      document.getElementById(reviewBriefingId)?.focus();
      return;
    }

    setReviewing(true);
    setReviewError(null);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await reviewAdminVolunteerAssignment(eventId, reviewTarget.id, {
        decision: reviewDecision,
        briefing_note: reviewBriefing.trim() || null,
      });
      setReviewTarget(null);
      const verb = updated.status === 'approved' ? 'Approved' : 'Declined';
      setActionSuccess(`${verb} ${updated.applicant.name} for "${updated.role_title}".`);
      await Promise.all([loadRoles(), loadAssignments()]);
    } catch (err) {
      setReviewError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(false);
    }
  };

  const handleCompleteOne = async (
    item: AdminVolunteerAssignmentView,
    outcome: VolunteerCompletionOutcome,
  ) => {
    if (busyRowId) return;
    setBusyRowId(item.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await completeAdminVolunteerAssignment(eventId, item.id, { outcome });
      const msg =
        outcome === 'completed'
          ? `Marked ${updated.applicant.name} completed for "${updated.role_title}".`
          : `Marked ${updated.applicant.name} as no-show for "${updated.role_title}".`;
      setActionSuccess(msg);
      await Promise.all([loadRoles(), loadAssignments()]);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyRowId(null);
    }
  };

  const handleBatchComplete = async (outcome: VolunteerCompletionOutcome) => {
    if (selectedIds.length === 0 || batchBusy) return;
    setBatchBusy(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const res = await batchCompleteAdminVolunteerAssignments(eventId, {
        assignment_ids: selectedIds,
        outcome,
      });
      const msg =
        outcome === 'completed'
          ? `Marked ${res.updated.length} volunteer shift(s) as completed.`
          : `Marked ${res.updated.length} volunteer shift(s) as no-show.`;
      setActionSuccess(msg);
      setSelectedIds([]);
      await Promise.all([loadRoles(), loadAssignments()]);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBatchBusy(false);
    }
  };

  const toggleSelection = (assignmentId: string, checked: boolean) => {
    setSelectedIds((prev) =>
      checked ? (prev.includes(assignmentId) ? prev : [...prev, assignmentId]) : prev.filter((id) => id !== assignmentId),
    );
  };

  const toggleSelectAll = (checked: boolean) => {
    setSelectedIds(checked ? completableIdsOnPage : []);
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6" data-slot="admin-event-volunteers-tab">
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="ui-flex ui-flex-col ui-gap-4">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
            <div>
              <h2
                id={rolesHeadingId}
                className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong"
              >
                Volunteer roles
              </h2>
              <p className="ui-m-0 ui-mt-1 text-sm text-text-muted">
                Define helper shifts with dedicated capacity limits separate from attendee seats.
                Event starts {formatEventDateTime(eventStartsAt)}.
              </p>
            </div>
            {canMutateRoles ? (
              <Button type="button" onClick={openCreateRole} className="min-h-control-md sm:min-h-0">
                <Plus size={14} aria-hidden="true" />
                Add volunteer role
              </Button>
            ) : null}
          </div>

          {rolesLoading ? (
            <LoadingState label="Loading volunteer roles" />
          ) : rolesError ? (
            <Alert tone="destructive">{rolesError}</Alert>
          ) : roles.length === 0 ? (
            <EmptyState
              title="No volunteer roles yet"
              description="Add a volunteer role so community members can sign up to help run this event."
            />
          ) : (
            <div
              tabIndex={0}
              role="region"
              aria-labelledby={rolesHeadingId}
              className="wave5-table-wrapper"
            >
              <table className="wave5-table wave5-table-stacked">
                <caption className="sr-only">Volunteer roles and slot capacity</caption>
                <thead>
                  <tr>
                    <th scope="col">Role</th>
                    <th scope="col">Filled</th>
                    <th scope="col">Pending</th>
                    <th scope="col">Completed</th>
                    <th scope="col">Status</th>
                    <th scope="col">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {roles.map((role) => (
                    <tr key={role.id}>
                      <th scope="row">
                        <div className="min-w-0">
                          <div className="font-semibold text-text-strong">{role.title}</div>
                          {role.description ? (
                            <p className="ui-m-0 ui-mt-0.5 text-xs font-normal text-text-muted break-words">
                              {role.description}
                            </p>
                          ) : null}
                        </div>
                      </th>
                      <td data-label="Filled" className="tabular-nums">
                        {role.approved_count} / {role.capacity}
                      </td>
                      <td data-label="Pending" className="tabular-nums">
                        {role.pending_count}
                      </td>
                      <td data-label="Completed" className="tabular-nums">
                        {role.completed_count}
                      </td>
                      <td data-label="Status">
                        <StatusPill tone={volunteerRoleTone(role.status)}>
                          {volunteerRoleStatusLabel(role.status)}
                        </StatusPill>
                      </td>
                      <td data-label="Actions">
                        <div className="ui-flex ui-flex-wrap ui-gap-2">
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            aria-label={`Edit ${role.title}`}
                            disabled={!canMutateRoles && role.status === 'archived'}
                            onClick={() => openEditRole(role)}
                          >
                            <Pencil size={14} aria-hidden="true" />
                            Edit
                          </Button>
                          {role.status !== 'archived' ? (
                            <Button
                              type="button"
                              size="sm"
                              variant="outline"
                              aria-label={`Archive ${role.title}`}
                              onClick={() => setArchiveTarget(role)}
                            >
                              <Trash2 size={14} aria-hidden="true" />
                              Archive
                            </Button>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </Card>

      <div className="ui-flex ui-flex-col ui-gap-4">
        <h2
          id={assignmentsHeadingId}
          className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong"
        >
          Volunteer applications &amp; roster
        </h2>

        <AdminFilterBar gridClassName="xl:grid-cols-2">
          <AdminFilterField label="Status" htmlFor={filterStatusId}>
            <NativeSelect
              id={filterStatusId}
              value={statusFilter}
              onChange={(e) => {
                setStatusFilter(e.target.value as VolunteerAssignmentStatus | '');
                setPage(1);
              }}
            >
              <option value="">All statuses</option>
              <option value="pending">Pending review</option>
              <option value="approved">Approved</option>
              <option value="completed">Completed</option>
              <option value="no_show">No-show</option>
              <option value="declined">Declined</option>
              <option value="withdrawn">Withdrawn</option>
            </NativeSelect>
          </AdminFilterField>

          <AdminFilterField label="Role" htmlFor={filterRoleId}>
            <NativeSelect
              id={filterRoleId}
              value={roleFilter}
              onChange={(e) => {
                setRoleFilter(e.target.value);
                setPage(1);
              }}
            >
              <option value="">All volunteer roles</option>
              {roles.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.title}
                </option>
              ))}
            </NativeSelect>
          </AdminFilterField>
        </AdminFilterBar>

        {completableIdsOnPage.length > 0 ? (
          <Card>
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
              <div className="ui-flex ui-items-center ui-gap-3">
                <Checkbox
                  id="select-all-approved-volunteers"
                  checked={allCompletableSelected}
                  onCheckedChange={(checked) => toggleSelectAll(checked === true)}
                />
                <label
                  htmlFor="select-all-approved-volunteers"
                  className="text-sm font-medium text-text-strong cursor-pointer"
                >
                  Select all approved shifts on page ({selectedIds.length} selected)
                </label>
              </div>
              <div className="ui-flex ui-flex-wrap ui-gap-2">
                <Button
                  type="button"
                  size="sm"
                  disabled={selectedIds.length === 0 || batchBusy}
                  loading={batchBusy}
                  onClick={() => void handleBatchComplete('completed')}
                >
                  <ClipboardCheck size={14} aria-hidden="true" />
                  Mark completed ({selectedIds.length})
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={selectedIds.length === 0 || batchBusy}
                  onClick={() => void handleBatchComplete('no_show')}
                >
                  <UserX size={14} aria-hidden="true" />
                  Mark no-show ({selectedIds.length})
                </Button>
              </div>
            </div>
          </Card>
        ) : null}

        {assignmentsLoading ? (
          <LoadingState label="Loading volunteer applications" />
        ) : assignmentsError ? (
          <Alert tone="destructive">{assignmentsError}</Alert>
        ) : assignments.length === 0 ? (
          <EmptyState
            title="No volunteer applications match"
            description="Adjust filters above or wait for members to apply on the public event page."
          />
        ) : (
          <PaginatedList meta={assignmentsRes?.meta} onPageChange={setPage}>
            <div
              tabIndex={0}
              role="region"
              aria-labelledby={assignmentsHeadingId}
              className="wave5-table-wrapper"
            >
              <table className="wave5-table wave5-table-stacked">
                <caption className="sr-only">Volunteer applications and shift statuses</caption>
                <thead>
                  <tr>
                    <th scope="col">Volunteer</th>
                    <th scope="col">Role</th>
                    <th scope="col">Status</th>
                    <th scope="col">Notes</th>
                    <th scope="col">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {assignments.map((item) => {
                    const isSelf = Boolean(currentUserId && item.applicant.id === currentUserId);
                    const isCompletable = item.status === 'approved' && !isSelf;
                    const checked = selectedIds.includes(item.id);
                    return (
                      <tr key={item.id}>
                        <th scope="row">
                          <div className="ui-flex ui-items-start ui-gap-2.5">
                            {isCompletable ? (
                              <Checkbox
                                aria-label={`Select ${item.applicant.name}`}
                                checked={checked}
                                onCheckedChange={(next) => toggleSelection(item.id, next === true)}
                              />
                            ) : null}
                            <div className="min-w-0">
                              <div className="font-semibold text-text-strong">
                                {item.applicant.name}
                              </div>
                              {(item.applicant.job_title || item.applicant.company_name) ? (
                                <div className="text-xs font-normal text-text-muted">
                                  {[item.applicant.job_title, item.applicant.company_name]
                                    .filter(Boolean)
                                    .join(' · ')}
                                </div>
                              ) : null}
                            </div>
                          </div>
                        </th>
                        <td data-label="Role">{item.role_title}</td>
                        <td data-label="Status">
                          <StatusPill tone={volunteerAssignmentTone(item.status)}>
                            {volunteerAssignmentStatusLabel(item.status)}
                          </StatusPill>
                        </td>
                        <td data-label="Notes">
                          <div className="ui-flex ui-flex-col ui-gap-1 text-xs text-text-muted">
                            {item.motivation ? (
                              <p className="ui-m-0 break-words">
                                <span className="font-medium text-text-strong">Motivation:</span>{' '}
                                {item.motivation}
                              </p>
                            ) : null}
                            {item.briefing_note ? (
                              <p className="ui-m-0 break-words">
                                <span className="font-medium text-text-strong">Briefing:</span>{' '}
                                {item.briefing_note}
                              </p>
                            ) : null}
                            {!item.motivation && !item.briefing_note ? (
                              <span>Submitted {formatEventDateTime(item.created_at)}</span>
                            ) : null}
                          </div>
                        </td>
                        <td data-label="Actions">
                          {isSelf && (item.status === 'pending' || item.status === 'approved') ? (
                            <span className="text-xs text-text-subtle">
                              Self-review blocked (another organizer must review)
                            </span>
                          ) : item.status === 'pending' ? (
                            <div className="ui-flex ui-flex-wrap ui-gap-2">
                              <Button
                                type="button"
                                size="sm"
                                aria-label={`Approve ${item.applicant.name}`}
                                onClick={() => openReviewModal(item, 'approve')}
                              >
                                <UserCheck size={14} aria-hidden="true" />
                                Approve
                              </Button>
                              <Button
                                type="button"
                                size="sm"
                                variant="outline"
                                aria-label={`Decline ${item.applicant.name}`}
                                onClick={() => openReviewModal(item, 'decline')}
                              >
                                <UserX size={14} aria-hidden="true" />
                                Decline
                              </Button>
                            </div>
                          ) : item.status === 'approved' ? (
                            <div className="ui-flex ui-flex-wrap ui-gap-2">
                              <Button
                                type="button"
                                size="sm"
                                aria-label={`Mark ${item.applicant.name} completed`}
                                loading={busyRowId === item.id}
                                disabled={Boolean(busyRowId)}
                                onClick={() => void handleCompleteOne(item, 'completed')}
                              >
                                <CheckCircle2 size={14} aria-hidden="true" />
                                Mark completed
                              </Button>
                              <Button
                                type="button"
                                size="sm"
                                variant="outline"
                                aria-label={`Mark ${item.applicant.name} no-show`}
                                disabled={Boolean(busyRowId)}
                                onClick={() => void handleCompleteOne(item, 'no_show')}
                              >
                                No-show
                              </Button>
                            </div>
                          ) : (
                            <span className="text-xs text-text-subtle">
                              {item.confirmed_at
                                ? `Recorded ${formatEventDateTime(item.confirmed_at)}`
                                : item.reviewed_at
                                  ? `Reviewed ${formatEventDateTime(item.reviewed_at)}`
                                  : 'Closed'}
                            </span>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </PaginatedList>
        )}
      </div>

      <Modal
        open={roleModalOpen}
        title={editingRole ? `Edit volunteer role — ${editingRole.title}` : 'Add volunteer role'}
        onClose={() => {
          if (!roleSaving) setRoleModalOpen(false);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={roleSaving}
              onClick={() => setRoleModalOpen(false)}
            >
              Cancel
            </Button>
            <Button type="submit" form={roleFormId} loading={roleSaving}>
              {editingRole ? 'Save role changes' : 'Create volunteer role'}
            </Button>
          </>
        }
      >
        <form id={roleFormId} className="form-stack" onSubmit={handleSaveRole} noValidate>
          {roleFormError ? <Alert tone="destructive">{roleFormError}</Alert> : null}
          <TextInput
            id={roleTitleId}
            name="title"
            label="Role title"
            required
            maxLength={TITLE_MAX}
            autoFocus
            disabled={roleSaving}
            value={roleTitle}
            aria-invalid={Boolean(roleFieldErrors.title)}
            onChange={(e) => {
              setRoleTitle(e.target.value);
              if (roleFieldErrors.title) {
                setRoleFieldErrors((prev) => ({ ...prev, title: '' }));
              }
            }}
            error={roleFieldErrors.title || undefined}
          />
          <TextareaField
            id={roleDescId}
            name="description"
            label="Shift description (optional)"
            rows={3}
            maxLength={DESC_MAX}
            disabled={roleSaving}
            value={roleDesc}
            aria-invalid={Boolean(roleFieldErrors.description)}
            onChange={(e) => {
              setRoleDesc(e.target.value);
              if (roleFieldErrors.description) {
                setRoleFieldErrors((prev) => ({ ...prev, description: '' }));
              }
            }}
            error={roleFieldErrors.description || undefined}
          />
          <div className="grid ui-gap-4 sm:grid-cols-2">
            <TextInput
              id={roleCapId}
              name="capacity"
              type="text"
              inputMode="numeric"
              label="Slot capacity"
              required
              disabled={roleSaving}
              value={roleCapacity}
              aria-invalid={Boolean(roleFieldErrors.capacity)}
              onChange={(e) => {
                setRoleCapacity(e.target.value);
                if (roleFieldErrors.capacity) {
                  setRoleFieldErrors((prev) => ({ ...prev, capacity: '' }));
                }
              }}
              error={roleFieldErrors.capacity || undefined}
              hint="Between 1 and 500 volunteers."
            />
            <TextInput
              id={roleOrderId}
              name="display_order"
              type="text"
              inputMode="numeric"
              label="Display order"
              disabled={roleSaving}
              value={roleOrder}
              aria-invalid={Boolean(roleFieldErrors.display_order)}
              onChange={(e) => {
                setRoleOrder(e.target.value);
                if (roleFieldErrors.display_order) {
                  setRoleFieldErrors((prev) => ({ ...prev, display_order: '' }));
                }
              }}
              error={roleFieldErrors.display_order || undefined}
            />
          </div>
          {editingRole ? (
            <SelectField
              id={roleStatusId}
              name="status"
              label="Application visibility"
              disabled={roleSaving}
              value={roleStatus}
              onChange={(e) => setRoleStatus(e.target.value as VolunteerRoleStatus)}
            >
              <option value="open">Open for applications</option>
              <option value="closed">Closed (no new applications)</option>
              <option value="archived">Archived</option>
            </SelectField>
          ) : null}
        </form>
      </Modal>

      <Modal
        open={Boolean(reviewTarget)}
        title={
          reviewTarget
            ? `Review ${reviewTarget.applicant.name} — ${reviewTarget.role_title}`
            : 'Review volunteer application'
        }
        onClose={() => {
          if (!reviewing) setReviewTarget(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={reviewing}
              onClick={() => setReviewTarget(null)}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form={reviewFormId}
              variant={reviewDecision === 'decline' ? 'destructive' : 'primary'}
              loading={reviewing}
            >
              {reviewDecision === 'approve' ? 'Confirm approval' : 'Confirm decline'}
            </Button>
          </>
        }
      >
        {reviewTarget ? (
          <form id={reviewFormId} className="form-stack" onSubmit={handleReviewSubmit} noValidate>
            {reviewError ? <Alert tone="destructive">{reviewError}</Alert> : null}
            <fieldset className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline p-3">
              <legend className="px-1 text-sm font-medium text-text-strong">Decision</legend>
              <div className="ui-flex ui-items-center ui-gap-2">
                <input
                  id={`${reviewFormId}-approve`}
                  type="radio"
                  name="review_decision"
                  value="approve"
                  checked={reviewDecision === 'approve'}
                  onChange={() => setReviewDecision('approve')}
                />
                <label htmlFor={`${reviewFormId}-approve`} className="text-sm text-text-default cursor-pointer">
                  Approve volunteer assignment
                </label>
              </div>
              <div className="ui-flex ui-items-center ui-gap-2">
                <input
                  id={`${reviewFormId}-decline`}
                  type="radio"
                  name="review_decision"
                  value="decline"
                  checked={reviewDecision === 'decline'}
                  onChange={() => setReviewDecision('decline')}
                />
                <label htmlFor={`${reviewFormId}-decline`} className="text-sm text-text-default cursor-pointer">
                  Decline application
                </label>
              </div>
            </fieldset>

            <TextareaField
              id={reviewBriefingId}
              name="briefing_note"
              label={
                reviewDecision === 'approve'
                  ? 'Briefing note / shift instructions (optional)'
                  : 'Feedback note for applicant (optional)'
              }
              rows={3}
              maxLength={BRIEFING_MAX}
              disabled={reviewing}
              value={reviewBriefing}
              aria-invalid={Boolean(reviewBriefingError)}
              onChange={(e) => {
                setReviewBriefing(e.target.value);
                if (reviewBriefingError) setReviewBriefingError(undefined);
              }}
              error={reviewBriefingError}
            />
          </form>
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        title="Archive volunteer role?"
        description={
          archiveTarget
            ? `Archiving "${archiveTarget.title}" hides it from public volunteer sign-ups while keeping existing assignments intact.`
            : ''
        }
        confirmLabel="Archive role"
        cancelLabel="Keep role"
        destructive
        busy={archiving}
        onConfirm={() => void handleConfirmArchive()}
        onCancel={() => {
          if (!archiving) setArchiveTarget(null);
        }}
      />
    </div>
  );
}
