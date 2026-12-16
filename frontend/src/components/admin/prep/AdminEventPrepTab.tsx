import { useCallback, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../../hooks/useEventStream';
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  FolderKanban,
  Pencil,
  Plus,
  Trash2,
} from 'lucide-react';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { Badge, Card } from '../../ui/Card';
import { ConfirmDialog } from '../../ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../../ui/Feedback';
import { NativeSelect } from '../../ui/NativeSelect';
import {
  deleteAdminEventPrepTask,
  getAdminEventPrepChecklist,
  reorderAdminEventPrepTasks,
  updateAdminEventPrepTask,
} from '../../../lib/eventPrepApi';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { formatEventDateTime } from '../../../lib/format';
import {
  PREP_ASSIGNEE_ROLE_LABELS,
  PREP_CATEGORIES,
  PREP_CATEGORY_META,
  PREP_STATUS_LABELS,
  formatDueStatusLabel,
} from '../../../lib/prepCategories';
import type {
  EventPrepChecklistResponse,
  EventStatus,
  PrepCategory,
  PrepChecklistSummaryView,
  PrepTaskStatus,
  PrepTaskView,
} from '../../../types/api';
import { ApplyPrepTemplateModal } from './ApplyPrepTemplateModal';
import { PrepTaskModal } from './PrepTaskModal';

type CategoryFilter = 'all' | PrepCategory;
type StatusFilter = 'all' | 'open' | 'overdue' | 'done' | 'skipped';
type AssigneeFilter = 'all' | 'mine' | 'unassigned' | string;
type ViewMode = 'grouped' | 'order' | 'due_date';

function buildSummaryFromTasks(
  tasks: PrepTaskView[],
  appliedTemplateIds: string[],
): PrepChecklistSummaryView {
  let todo = 0;
  let inProgress = 0;
  let done = 0;
  let skipped = 0;
  let overdue = 0;
  for (const t of tasks) {
    if (t.status === 'todo') todo += 1;
    else if (t.status === 'in_progress') inProgress += 1;
    else if (t.status === 'done') done += 1;
    else if (t.status === 'skipped') skipped += 1;
    if (t.is_overdue) overdue += 1;
  }
  const total = tasks.length;
  const actionable = total - skipped;
  const completionPct = actionable === 0 ? 0 : Math.floor((done * 100) / actionable);
  return {
    total_tasks: total,
    actionable_tasks: actionable,
    todo_count: todo,
    in_progress_count: inProgress,
    done_count: done,
    skipped_count: skipped,
    overdue_count: overdue,
    completion_pct: completionPct,
    applied_template_ids: appliedTemplateIds,
  };
}

export interface AdminEventPrepTabProps {
  eventId: string;
  eventStartsAt: string;
  eventTimezone?: string | null;
  eventStatus: EventStatus;
  currentUserId?: string;
  canManageTemplates?: boolean;
  onSummaryChange?: (summary: PrepChecklistSummaryView) => void;
}

export function AdminEventPrepTab(props: AdminEventPrepTabProps) {
  return <EventPrepChecklist key={props.eventId} {...props} />;
}

function EventPrepChecklist({
  eventId,
  eventStartsAt,
  eventTimezone,
  eventStatus,
  currentUserId,
  canManageTemplates = false,
  onSummaryChange,
}: AdminEventPrepTabProps) {
  const statusSelectId = useId();
  const assigneeSelectId = useId();
  const viewModeId = useId();

  const [data, setData] = useState<EventPrepChecklistResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState('');

  const [categoryFilter, setCategoryFilter] = useState<CategoryFilter>('all');
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all');
  const [assigneeFilter, setAssigneeFilter] = useState<AssigneeFilter>('all');
  const [viewMode, setViewMode] = useState<ViewMode>('grouped');

  const [mutatingIds, setMutatingIds] = useState<Set<string>>(new Set());
  const [reordering, setReordering] = useState(false);

  const [applyModalOpen, setApplyModalOpen] = useState(false);
  const [taskModalState, setTaskModalState] = useState<
    { open: false } | { open: true; mode: 'create' | 'edit'; task?: PrepTaskView }
  >({ open: false });
  const [deleteTarget, setDeleteTarget] = useState<PrepTaskView | null>(null);
  const [deleting, setDeleting] = useState(false);

  const isReadOnly = eventStatus === 'cancelled';
  const dataRef = useRef<EventPrepChecklistResponse | null>(null);
  const checklistLoad = useRef<AbortController | null>(null);
  const active = useRef(false);
  const summaryListener = useRef(onSummaryChange);
  useLayoutEffect(() => {
    summaryListener.current = onSummaryChange;
  }, [onSummaryChange]);

  const applyChecklist = useCallback((next: EventPrepChecklistResponse) => {
    dataRef.current = next;
    setData(next);
    summaryListener.current?.(next.summary);
  }, []);

  const loadChecklist = useCallback(
    async (silent = false) => {
      if (!active.current) return;
      checklistLoad.current?.abort();
      const controller = new AbortController();
      checklistLoad.current = controller;
      const { signal } = controller;
      const skipSpinner = silent && dataRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await getAdminEventPrepChecklist(eventId, signal);
        if (signal.aborted) return;
        applyChecklist(res);
        setLoadError(null);
      } catch (err) {
        if (!signal.aborted && !skipSpinner) setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal.aborted) {
          checklistLoad.current = null;
          setLoading(false);
        }
      }
    },
    [applyChecklist, eventId],
  );

  useLayoutEffect(() => {
    active.current = true;
    const mount = new AbortController();
    void Promise.resolve().then(() => {
      if (!mount.signal.aborted && !checklistLoad.current) void loadChecklist();
    });
    return () => {
      active.current = false;
      mount.abort();
      checklistLoad.current?.abort();
      checklistLoad.current = null;
    };
  }, [loadChecklist]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['event:' + eventId + ':prep'],
    onEvent: () => void loadChecklist(true),
    onResync: () => void loadChecklist(true),
  });

  const applyMutationResult = (
    snapshotBeforeWrite: EventPrepChecklistResponse | null,
    update: (current: EventPrepChecklistResponse) => EventPrepChecklistResponse,
  ) => {
    if (!active.current || !dataRef.current) return;
    const current = dataRef.current;
    const snapshotChanged = current !== snapshotBeforeWrite;
    const refreshPending = checklistLoad.current !== null;
    if (!snapshotChanged) {
      const next = update(current);
      if (next !== current) applyChecklist(next);
    }
    // A GET can see this write before its response arrives. Read again after
    // the write to reconcile any changes that an overlapping request missed.
    if (snapshotChanged || refreshPending) void loadChecklist(true);
  };

  const updateTasks = (
    snapshotBeforeWrite: EventPrepChecklistResponse | null,
    update: (tasks: PrepTaskView[]) => PrepTaskView[],
  ) => {
    applyMutationResult(snapshotBeforeWrite, (current) => {
      const tasks = update(current.tasks);
      if (tasks === current.tasks) return current;
      const summary = buildSummaryFromTasks(tasks, current.summary.applied_template_ids);
      return { ...current, tasks, summary };
    });
  };

  const applyTaskPatchToState = (
    snapshotBeforeWrite: EventPrepChecklistResponse | null,
    updatedTask: PrepTaskView,
  ) => {
    updateTasks(snapshotBeforeWrite, (tasks) =>
      tasks.map((task) => task.id === updatedTask.id ? updatedTask : task),
    );
  };

  const handleToggleDone = async (task: PrepTaskView) => {
    if (isReadOnly || mutatingIds.has(task.id)) return;
    const nextStatus: PrepTaskStatus = task.status === 'done' ? 'todo' : 'done';
    setActionError(null);
    setMutatingIds((prev) => new Set(prev).add(task.id));
    try {
      const updated = await updateAdminEventPrepTask(eventId, task.id, { status: nextStatus });
      applyTaskPatchToState(data, updated);
      setAnnouncement(`Task ${task.title} marked as ${PREP_STATUS_LABELS[nextStatus]}.`);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setMutatingIds((prev) => {
        const copy = new Set(prev);
        copy.delete(task.id);
        return copy;
      });
    }
  };

  const handleInlineStatusChange = async (task: PrepTaskView, nextStatus: PrepTaskStatus) => {
    if (isReadOnly || mutatingIds.has(task.id) || task.status === nextStatus) return;
    setActionError(null);
    setMutatingIds((prev) => new Set(prev).add(task.id));
    try {
      const updated = await updateAdminEventPrepTask(eventId, task.id, { status: nextStatus });
      applyTaskPatchToState(data, updated);
      setAnnouncement(`Task ${task.title} status updated to ${PREP_STATUS_LABELS[nextStatus]}.`);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setMutatingIds((prev) => {
        const copy = new Set(prev);
        copy.delete(task.id);
        return copy;
      });
    }
  };

  const handleInlineAssigneeChange = async (task: PrepTaskView, nextAssigneeId: string) => {
    if (isReadOnly || mutatingIds.has(task.id)) return;
    setActionError(null);
    setMutatingIds((prev) => new Set(prev).add(task.id));
    try {
      const updated = await updateAdminEventPrepTask(eventId, task.id, {
        assignee_user_id: nextAssigneeId || null,
      });
      applyTaskPatchToState(data, updated);
      setAnnouncement(
        updated.assignee
          ? `Assigned ${task.title} to ${updated.assignee.display_name}.`
          : `Unassigned ${task.title}.`,
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setMutatingIds((prev) => {
        const copy = new Set(prev);
        copy.delete(task.id);
        return copy;
      });
    }
  };

  const handleMoveTask = async (taskId: string, direction: -1 | 1, scopedCategory?: PrepCategory) => {
    if (!data || isReadOnly || reordering) return;
    const allTasks = [...data.tasks];
    if (scopedCategory) {
      const categoryIndices: number[] = [];
      allTasks.forEach((t, idx) => {
        if (t.category === scopedCategory) categoryIndices.push(idx);
      });
      const posInCat = categoryIndices.findIndex((idx) => allTasks[idx].id === taskId);
      const targetPosInCat = posInCat + direction;
      if (posInCat < 0 || targetPosInCat < 0 || targetPosInCat >= categoryIndices.length) {
        return;
      }
      const a = categoryIndices[posInCat];
      const b = categoryIndices[targetPosInCat];
      [allTasks[a], allTasks[b]] = [allTasks[b], allTasks[a]];
    } else {
      const idx = allTasks.findIndex((t) => t.id === taskId);
      const swapIdx = idx + direction;
      if (idx < 0 || swapIdx < 0 || swapIdx >= allTasks.length) {
        return;
      }
      [allTasks[idx], allTasks[swapIdx]] = [allTasks[swapIdx], allTasks[idx]];
    }

    setReordering(true);
    setActionError(null);
    try {
      const next = await reorderAdminEventPrepTasks(eventId, {
        task_ids: allTasks.map((t) => t.id),
      });
      applyMutationResult(data, () => next);
      setAnnouncement('Prep tasks reordered.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReordering(false);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget || deleting) return;
    setDeleting(true);
    setActionError(null);
    try {
      await deleteAdminEventPrepTask(eventId, deleteTarget.id);
      const removed = deleteTarget;
      setDeleteTarget(null);
      updateTasks(data, (tasks) => tasks.filter((task) => task.id !== removed.id));
      setAnnouncement(`Deleted task ${removed.title}.`);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

  const filteredTasks = useMemo(() => {
    if (!data) return [];
    const list = data.tasks.filter((t) => {
      if (categoryFilter !== 'all' && t.category !== categoryFilter) {
        return false;
      }
      if (statusFilter === 'open' && t.status !== 'todo' && t.status !== 'in_progress') {
        return false;
      }
      if (statusFilter === 'overdue' && !t.is_overdue) {
        return false;
      }
      if (statusFilter === 'done' && t.status !== 'done') {
        return false;
      }
      if (statusFilter === 'skipped' && t.status !== 'skipped') {
        return false;
      }
      if (assigneeFilter === 'mine') {
        if (!currentUserId || t.assignee?.user_id !== currentUserId) return false;
      } else if (assigneeFilter === 'unassigned') {
        if (t.assignee !== null) return false;
      } else if (assigneeFilter !== 'all') {
        if (t.assignee?.user_id !== assigneeFilter) return false;
      }
      return true;
    });

    if (viewMode === 'due_date') {
      return [...list].sort((a, b) => {
        if (a.due_at && b.due_at) {
          return Date.parse(a.due_at) - Date.parse(b.due_at);
        }
        if (a.due_at) return -1;
        if (b.due_at) return 1;
        return a.display_order - b.display_order;
      });
    }
    return list;
  }, [data, categoryFilter, statusFilter, assigneeFilter, currentUserId, viewMode]);

  const filtersActive =
    categoryFilter !== 'all' || statusFilter !== 'all' || assigneeFilter !== 'all';

  if (loading) {
    return <LoadingState label="Loading event prep checklist…" />;
  }

  if (loadError || !data) {
    return (
      <Card>
        <div className="ui-flex-col ui-gap-3">
          <Alert tone="destructive" title="Could not load event prep checklist">
            {loadError ?? 'Unable to load prep tasks.'}
          </Alert>
          <div>
            <Button type="button" variant="secondary" onClick={() => void loadChecklist()}>
              Retry
            </Button>
          </div>
        </div>
      </Card>
    );
  }

  const { summary, eligible_assignees } = data;
  const maxProgress = summary.actionable_tasks > 0 ? summary.actionable_tasks : 1;
  const isComplete =
    summary.actionable_tasks > 0 && summary.done_count === summary.actionable_tasks;

  const renderTaskCard = (
    task: PrepTaskView,
    indexInList: number,
    totalInList: number,
    scopedCategory?: PrepCategory,
  ) => {
    const dueInfo = formatDueStatusLabel(task.due_at, task.status);
    const busy = mutatingIds.has(task.id) || reordering;
    const toggleId = `prep-toggle-${task.id}`;
    const nextActionLabel =
      task.status === 'done'
        ? `Mark '${task.title}' as to do`
        : `Mark '${task.title}' as done`;

    return (
      <li
        key={task.id}
        className="rounded-lg border border-solid border-border-hairline bg-surface-base p-4"
      >
        <div className="ui-flex ui-flex-col ui-gap-3 md:flex-row md:items-start md:justify-between">
          <div className="ui-flex ui-items-start ui-gap-3 min-w-0 flex-1">
            <div className="prep-task-toggle ui-flex ui-items-center ui-justify-center shrink-0">
              <input
                type="checkbox"
                id={toggleId}
                aria-label={nextActionLabel}
                className="size-5 min-w-5 shrink-0 cursor-pointer accent-action-primary"
                checked={task.status === 'done'}
                disabled={isReadOnly || busy}
                onChange={() => void handleToggleDone(task)}
              />
            </div>

            <div className="min-w-0 flex-1 ui-flex-col ui-gap-1">
              <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
                <Badge tone="outline">
                  {PREP_CATEGORY_META[task.category]?.label ?? task.category}
                </Badge>
                <span
                  className={
                    task.status === 'done' || task.status === 'skipped'
                      ? 'font-medium text-text-muted line-through'
                      : 'font-medium text-text-strong'
                  }
                >
                  {task.title}
                </span>
                {task.is_overdue && dueInfo ? (
                  <Badge tone="destructive">
                    <AlertTriangle size={12} aria-hidden="true" />
                    <span>{dueInfo.label}</span>
                  </Badge>
                ) : dueInfo ? (
                  <Badge tone="neutral">{dueInfo.label}</Badge>
                ) : null}
                {task.status === 'done' ? (
                  <Badge tone="ink">
                    <Check size={12} aria-hidden="true" />
                    <span>Done</span>
                  </Badge>
                ) : task.status === 'skipped' ? (
                  <Badge tone="outline">Skipped</Badge>
                ) : null}
              </div>

              {task.notes ? (
                <p className="m-0 text-sm text-text-muted whitespace-pre-line">{task.notes}</p>
              ) : null}

              <div className="ui-flex ui-items-center ui-gap-3 flex-wrap text-xs text-text-muted">
                {task.due_at ? (
                  <span>Due: {formatEventDateTime(task.due_at)}</span>
                ) : (
                  <span>No due date</span>
                )}
                {task.completed_at ? (
                  <span>
                    Completed {formatEventDateTime(task.completed_at)}
                    {task.completed_by_name ? ` by ${task.completed_by_name}` : ''}
                  </span>
                ) : null}
              </div>
            </div>
          </div>

          <div className="ui-flex ui-flex-col ui-gap-2 sm:flex-row sm:items-center sm:flex-wrap shrink-0">
            <NativeSelect
              aria-label={`Assignee for ${task.title}`}
              value={task.assignee?.user_id ?? ''}
              disabled={isReadOnly || busy}
              onChange={(e) => void handleInlineAssigneeChange(task, e.target.value)}
            >
              <option value="">Unassigned</option>
              {eligible_assignees.map((person) => (
                <option key={person.user_id} value={person.user_id}>
                  {person.display_name} ({PREP_ASSIGNEE_ROLE_LABELS[person.role_label]})
                </option>
              ))}
            </NativeSelect>

            <NativeSelect
              aria-label={`Status for ${task.title}`}
              value={task.status}
              disabled={isReadOnly || busy}
              onChange={(e) =>
                void handleInlineStatusChange(task, e.target.value as PrepTaskStatus)
              }
            >
              {(['todo', 'in_progress', 'done', 'skipped'] as PrepTaskStatus[]).map((st) => (
                <option key={st} value={st}>
                  {PREP_STATUS_LABELS[st]}
                </option>
              ))}
            </NativeSelect>

            {!isReadOnly && viewMode !== 'due_date' && !filtersActive ? (
              <div className="ui-flex ui-items-center ui-gap-1">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  aria-label={`Move ${task.title} up`}
                  disabled={busy || indexInList === 0}
                  onClick={() => void handleMoveTask(task.id, -1, scopedCategory)}
                >
                  <ArrowUp size={14} aria-hidden="true" />
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  aria-label={`Move ${task.title} down`}
                  disabled={busy || indexInList === totalInList - 1}
                  onClick={() => void handleMoveTask(task.id, 1, scopedCategory)}
                >
                  <ArrowDown size={14} aria-hidden="true" />
                </Button>
              </div>
            ) : null}

            {!isReadOnly ? (
              <div className="ui-flex ui-items-center ui-gap-1">
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  aria-label={`Edit ${task.title}`}
                  disabled={busy}
                  onClick={() => setTaskModalState({ open: true, mode: 'edit', task })}
                >
                  <Pencil size={14} aria-hidden="true" />
                  <span className="sr-only">Edit</span>
                </Button>
                <Button
                  type="button"
                  variant="destructive-outline"
                  size="sm"
                  aria-label={`Delete ${task.title}`}
                  disabled={busy}
                  onClick={() => setDeleteTarget(task)}
                >
                  <Trash2 size={14} aria-hidden="true" />
                  <span className="sr-only">Delete</span>
                </Button>
              </div>
            ) : null}
          </div>
        </div>
      </li>
    );
  };

  const checklistHeading = (
    <h2 className="m-0 text-lg font-semibold text-text-strong">
      Internal Event Prep Checklist
    </h2>
  );

  const manageTemplatesLink = canManageTemplates ? (
    <Button asChild variant="outline" size="sm">
      <Link to="/admin/events/prep-templates">Manage templates</Link>
    </Button>
  ) : null;

  return (
    <div className="ui-flex-col ui-gap-4 min-w-0">
      <div role="status" aria-live="polite" className="sr-only">
        {announcement}
      </div>

      {isReadOnly ? (
        <Alert tone="warning" title="Read-only checklist">
          This event is cancelled. Existing prep checklist tasks are preserved for audit reference
          and cannot be modified.
        </Alert>
      ) : null}

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      {data.tasks.length > 0 ? (
        <Card>
          <div className="ui-flex-col ui-gap-4">
            <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 flex-wrap">
              <div className="ui-flex-col ui-gap-1">
                {checklistHeading}
                <p className="m-0 text-sm text-text-muted">
                  Organizer-only operational tasks (visible to global admins and assigned
                  co-organizers).
                </p>
              </div>

              <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
                {manageTemplatesLink}
                {!isReadOnly ? (
                  <>
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      onClick={() => setApplyModalOpen(true)}
                    >
                      <FolderKanban size={14} aria-hidden="true" />
                      Apply template
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => setTaskModalState({ open: true, mode: 'create' })}
                    >
                      <Plus size={14} aria-hidden="true" />
                      Add task
                    </Button>
                  </>
                ) : null}
              </div>
            </div>

            <div className="ui-flex-col ui-gap-2">
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-2 flex-wrap">
                <span className="text-sm font-medium text-text-strong">
                  {summary.done_count} of {summary.actionable_tasks} done ({summary.completion_pct}%)
                  {summary.skipped_count > 0 ? ` · ${summary.skipped_count} skipped` : ''}
                </span>
                {summary.overdue_count > 0 ? (
                  <Badge tone="destructive">
                    <AlertTriangle size={12} aria-hidden="true" />
                    <span>{summary.overdue_count} overdue</span>
                  </Badge>
                ) : null}
              </div>

              <progress
                className="prep-progress-bar"
                value={summary.done_count}
                max={maxProgress}
                data-complete={isComplete ? 'true' : 'false'}
                aria-label="Event prep completion"
              />
            </div>

            <div className="prep-kpi-grid">
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                <div className="text-xs text-text-muted">Done</div>
                <div className="text-lg font-semibold text-text-strong">{summary.done_count}</div>
              </div>
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                <div className="text-xs text-text-muted">Open</div>
                <div className="text-lg font-semibold text-text-strong">
                  {summary.todo_count + summary.in_progress_count}
                </div>
              </div>
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                <div className="text-xs text-text-muted">Overdue</div>
                <div className="text-lg font-semibold text-text-strong">{summary.overdue_count}</div>
              </div>
              <div className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
                <div className="text-xs text-text-muted">Skipped</div>
                <div className="text-lg font-semibold text-text-strong">{summary.skipped_count}</div>
              </div>
            </div>
          </div>
        </Card>
      ) : checklistHeading}

      {data.tasks.length === 0 ? (
        <EmptyState
          title="No prep tasks yet"
          description={isReadOnly
            ? 'No prep tasks were created for this event.'
            : 'Apply the Standard In-Person AWS Meetup template or add a custom task.'}
          action={
            !isReadOnly || manageTemplatesLink ? (
              <div className="ui-flex ui-items-center ui-justify-center ui-gap-2 flex-wrap">
                {!isReadOnly ? (
                  <>
                    <Button type="button" onClick={() => setApplyModalOpen(true)}>
                      <FolderKanban size={14} aria-hidden="true" />
                      Apply Standard AWS Meetup Template
                    </Button>
                    <Button
                      type="button"
                      variant="secondary"
                      onClick={() => setTaskModalState({ open: true, mode: 'create' })}
                    >
                      <Plus size={14} aria-hidden="true" />
                      Add custom task
                    </Button>
                  </>
                ) : null}
                {manageTemplatesLink}
              </div>
            ) : undefined
          }
        />
      ) : (
        <>
          <Card compact>
            <div role="search" aria-label="Filter prep tasks">
              <div className="ui-flex-col ui-gap-3">
                <div className="ui-flex ui-items-center ui-gap-2 flex-wrap" aria-label="Filter by category">
                  <Button
                    type="button"
                    size="sm"
                    variant={categoryFilter === 'all' ? 'primary' : 'outline'}
                    onClick={() => setCategoryFilter('all')}
                  >
                    All categories ({data.tasks.length})
                  </Button>
                  {PREP_CATEGORIES.map((cat) => {
                    const count = data.tasks.filter((t) => t.category === cat).length;
                    return (
                      <Button
                        key={cat}
                        type="button"
                        size="sm"
                        variant={categoryFilter === cat ? 'primary' : 'outline'}
                        onClick={() => setCategoryFilter(cat)}
                      >
                        {PREP_CATEGORY_META[cat].label} ({count})
                      </Button>
                    );
                  })}
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                  <div className="ui-flex-col ui-gap-1">
                    <label htmlFor={statusSelectId} className="text-xs font-medium text-text-muted">
                      Status
                    </label>
                    <NativeSelect
                      id={statusSelectId}
                      value={statusFilter}
                      onChange={(e) => setStatusFilter(e.target.value as StatusFilter)}
                    >
                      <option value="all">All statuses</option>
                      <option value="open">Open (To do &amp; In progress)</option>
                      <option value="overdue">Overdue only</option>
                      <option value="done">Done</option>
                      <option value="skipped">Skipped</option>
                    </NativeSelect>
                  </div>

                  <div className="ui-flex-col ui-gap-1">
                    <label
                      htmlFor={assigneeSelectId}
                      className="text-xs font-medium text-text-muted"
                    >
                      Assignee
                    </label>
                    <NativeSelect
                      id={assigneeSelectId}
                      value={assigneeFilter}
                      onChange={(e) => setAssigneeFilter(e.target.value)}
                    >
                      <option value="all">All assignees</option>
                      {currentUserId ? <option value="mine">Assigned to me</option> : null}
                      <option value="unassigned">Unassigned</option>
                      {eligible_assignees.map((person) => (
                        <option key={person.user_id} value={person.user_id}>
                          {person.display_name}
                        </option>
                      ))}
                    </NativeSelect>
                  </div>

                  <div className="ui-flex-col ui-gap-1">
                    <label htmlFor={viewModeId} className="text-xs font-medium text-text-muted">
                      Layout &amp; ordering
                    </label>
                    <NativeSelect
                      id={viewModeId}
                      value={viewMode}
                      onChange={(e) => setViewMode(e.target.value as ViewMode)}
                    >
                      <option value="grouped">Grouped by category</option>
                      <option value="due_date">Flat by due date</option>
                      <option value="order">Flat checklist order</option>
                    </NativeSelect>
                  </div>
                </div>
              </div>
            </div>
          </Card>

          {filteredTasks.length === 0 ? (
            <EmptyState
              title="No matching prep tasks"
              description="No prep checklist tasks match the active category, status, or assignee filters."
              action={
                <Button
                  type="button"
                  variant="secondary"
                  onClick={() => {
                    setCategoryFilter('all');
                    setStatusFilter('all');
                    setAssigneeFilter('all');
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : viewMode === 'grouped' ? (
            <div className="ui-flex-col ui-gap-4">
              {PREP_CATEGORIES.map((cat) => {
                const catTasks = filteredTasks.filter((t) => t.category === cat);
                if (catTasks.length === 0) return null;
                const catDone = catTasks.filter((t) => t.status === 'done').length;
                return (
                  <section key={cat} aria-label={`${PREP_CATEGORY_META[cat].label} tasks`}>
                    <div className="ui-flex-col ui-gap-2">
                      <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                        <h3 className="m-0 text-sm font-semibold text-text-strong">
                          {PREP_CATEGORY_META[cat].label}
                        </h3>
                        <Badge tone="neutral">
                          {catDone}/{catTasks.length} done
                        </Badge>
                      </div>
                      <ul className="m-0 flex flex-col gap-2 p-0 list-none">
                        {catTasks.map((task, idx) =>
                          renderTaskCard(task, idx, catTasks.length, cat),
                        )}
                      </ul>
                    </div>
                  </section>
                );
              })}
            </div>
          ) : (
            <ul className="m-0 flex flex-col gap-2 p-0 list-none">
              {filteredTasks.map((task, idx) => renderTaskCard(task, idx, filteredTasks.length))}
            </ul>
          )}
        </>
      )}

      <ApplyPrepTemplateModal
        open={applyModalOpen}
        eventId={eventId}
        eventStartsAt={eventStartsAt}
        eventTimezone={eventTimezone}
        appliedTemplateIds={summary.applied_template_ids}
        onApplied={(next, tplName) => {
          applyMutationResult(data, () => next);
          setAnnouncement(`Applied template ${tplName}.`);
        }}
        onClose={() => setApplyModalOpen(false)}
      />

      <PrepTaskModal
        open={taskModalState.open}
        mode={taskModalState.open ? taskModalState.mode : 'create'}
        eventId={eventId}
        eventTimezone={eventTimezone}
        task={taskModalState.open ? taskModalState.task : null}
        eligibleAssignees={eligible_assignees}
        onSaved={(saved) => {
          if (taskModalState.open && taskModalState.mode === 'edit') {
            applyTaskPatchToState(data, saved);
            setAnnouncement(`Updated task ${saved.title}.`);
          } else {
            updateTasks(data, (tasks) =>
              tasks.some((task) => task.id === saved.id) ? tasks : [...tasks, saved],
            );
            setAnnouncement(`Added task ${saved.title}.`);
          }
        }}
        onClose={() => setTaskModalState({ open: false })}
      />

      <ConfirmDialog
        open={deleteTarget !== null}
        title="Delete prep task"
        description={
          deleteTarget
            ? `Are you sure you want to delete "${deleteTarget.title}" from this event's prep checklist?`
            : ''
        }
        confirmLabel="Delete task"
        destructive
        busy={deleting}
        onConfirm={() => void handleConfirmDelete()}
        onCancel={() => !deleting && setDeleteTarget(null)}
      />
    </div>
  );
}
