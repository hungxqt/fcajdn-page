import { useEffect, useId, useState, type FormEvent } from 'react';
import { CalendarClock, FolderKanban } from 'lucide-react';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { Badge } from '../../ui/Card';
import { LoadingState } from '../../ui/Feedback';
import { SelectField } from '../../ui/FormFields';
import { Modal } from '../../ui/Modal';
import {
  applyAdminEventPrepTemplate,
  getPrepTemplate,
  listPrepTemplates,
} from '../../../lib/eventPrepApi';
import { ApiError } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { DEFAULT_DISPLAY_TIME_ZONE, formatEventDateTime } from '../../../lib/format';
import {
  PREP_CATEGORY_META,
  computeOffsetPreviewIso,
  formatPrepOffsetLabel,
} from '../../../lib/prepCategories';
import type {
  EventPrepChecklistResponse,
  PrepTemplateDetailView,
  PrepTemplateSummaryView,
} from '../../../types/api';

export interface ApplyPrepTemplateModalProps {
  open: boolean;
  eventId: string;
  eventStartsAt: string;
  eventTimezone?: string | null;
  appliedTemplateIds: string[];
  initialTemplateId?: string | null;
  onApplied: (nextChecklist: EventPrepChecklistResponse, templateName: string) => void;
  onClose: () => void;
}

export function ApplyPrepTemplateModal(props: ApplyPrepTemplateModalProps) {
  if (!props.open) {
    return null;
  }
  return <ApplyPrepTemplateModalInner key={props.eventId} {...props} />;
}

function ApplyPrepTemplateModalInner({
  eventId,
  eventStartsAt,
  eventTimezone,
  appliedTemplateIds,
  initialTemplateId,
  onApplied,
  onClose,
}: ApplyPrepTemplateModalProps) {
  const selectId = useId();
  const duplicateCheckboxId = useId();
  const formId = useId();

  const [templates, setTemplates] = useState<PrepTemplateSummaryView[]>([]);
  const [loadingList, setLoadingList] = useState(true);
  const [selectedId, setSelectedId] = useState('');
  const [detail, setDetail] = useState<PrepTemplateDetailView | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [allowDuplicate, setAllowDuplicate] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const controller = new AbortController();

    listPrepTemplates({ include_archived: false, signal: controller.signal })
      .then((res) => {
        if (controller.signal.aborted) return;
        setTemplates(res.templates);
        const preferred =
          (initialTemplateId && res.templates.some((t) => t.id === initialTemplateId)
            ? initialTemplateId
            : res.templates[0]?.id) ?? '';
        setSelectedId(preferred);
        if (preferred) {
          setLoadingDetail(true);
        }
      })
      .catch((err) => {
        if (controller.signal.aborted) return;
        setError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoadingList(false);
        }
      });

    return () => controller.abort();
  }, [initialTemplateId]);

  useEffect(() => {
    if (!selectedId) {
      return;
    }
    const controller = new AbortController();

    getPrepTemplate(selectedId, controller.signal)
      .then((tpl) => {
        if (!controller.signal.aborted) {
          setDetail(tpl);
        }
      })
      .catch((err) => {
        if (!controller.signal.aborted) {
          setError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoadingDetail(false);
        }
      });

    return () => controller.abort();
  }, [selectedId]);

  const alreadyApplied = Boolean(selectedId && appliedTemplateIds.includes(selectedId));
  const tz = eventTimezone || DEFAULT_DISPLAY_TIME_ZONE;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!selectedId) return;
    if (alreadyApplied && !allowDuplicate) {
      setError('Confirm adding duplicate tasks before applying this template again.');
      return;
    }

    setSubmitting(true);
    setError(null);
    try {
      const next = await applyAdminEventPrepTemplate(eventId, {
        template_id: selectedId,
        allow_duplicate: allowDuplicate,
      });
      const label =
        detail?.name || templates.find((t) => t.id === selectedId)?.name || 'Prep template';
      onApplied(next, label);
      onClose();
    } catch (err) {
      if (err instanceof ApiError && err.code === 'prep_template_already_applied') {
        setError('This template has already been applied. Check the confirmation box to add copies.');
      } else {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open
      title="Apply prep checklist template"
      size="lg"
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="submit"
            form={formId}
            loading={submitting}
            disabled={!selectedId || loadingList || (alreadyApplied && !allowDuplicate)}
          >
            <FolderKanban size={14} aria-hidden="true" />
            Apply template
          </Button>
        </>
      }
    >
      <form id={formId} className="form-stack" onSubmit={handleSubmit} noValidate>
        {error ? <Alert tone="destructive">{error}</Alert> : null}

        {loadingList ? (
          <LoadingState label="Loading prep checklist templates…" />
        ) : templates.length === 0 ? (
          <Alert tone="info">No active prep checklist templates are available yet.</Alert>
        ) : (
          <>
            <SelectField
              id={selectId}
              label="Template"
              value={selectedId}
              disabled={submitting}
              onChange={(e) => {
                setSelectedId(e.target.value);
                setDetail(null);
                setLoadingDetail(Boolean(e.target.value));
                setAllowDuplicate(false);
                setError(null);
              }}
            >
              {templates.map((tpl) => (
                <option key={tpl.id} value={tpl.id}>
                  {tpl.name} ({tpl.item_count} {tpl.item_count === 1 ? 'task' : 'tasks'})
                </option>
              ))}
            </SelectField>

            {alreadyApplied ? (
              <Alert tone="warning" title="Template already applied">
                <div className="ui-flex-col ui-gap-3">
                  <p className="m-0 text-sm">
                    This template has already been applied to this event. Applying it again appends
                    a fresh set of tasks without removing existing ones.
                  </p>
                  <div className="ui-flex ui-items-center ui-gap-2">
                    <input
                      type="checkbox"
                      id={duplicateCheckboxId}
                      className="size-5 min-w-5 shrink-0 cursor-pointer accent-action-primary"
                      checked={allowDuplicate}
                      disabled={submitting}
                      onChange={(e) => {
                        setAllowDuplicate(e.target.checked);
                        if (e.target.checked) setError(null);
                      }}
                    />
                    <label htmlFor={duplicateCheckboxId} className="text-sm font-medium cursor-pointer">
                      Add duplicate tasks from this template anyway
                    </label>
                  </div>
                </div>
              </Alert>
            ) : null}

            {loadingDetail ? (
              <LoadingState label="Calculating due dates…" />
            ) : detail ? (
              <div className="ui-flex-col ui-gap-3">
                {detail.description ? (
                  <p className="m-0 text-sm text-text-muted">{detail.description}</p>
                ) : null}
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2 text-xs text-text-muted">
                  <span>
                    Due dates calculated from event start ({formatEventDateTime(eventStartsAt)},{' '}
                    {tz})
                  </span>
                  <Badge tone="neutral">{detail.items.length} tasks</Badge>
                </div>
                <ul className="m-0 flex max-h-72 flex-col gap-2 overflow-y-auto p-0 list-none">
                  {detail.items.map((item) => {
                    const resolvedIso = computeOffsetPreviewIso(eventStartsAt, item.due_offset_days);
                    return (
                      <li
                        key={item.id}
                        className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3"
                      >
                        <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 flex-wrap">
                          <div className="min-w-0 flex-1 ui-flex-col ui-gap-1">
                            <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
                              <Badge tone="outline">
                                {PREP_CATEGORY_META[item.category]?.label ?? item.category}
                              </Badge>
                              <span className="text-sm font-medium text-text-strong">
                                {item.title}
                              </span>
                            </div>
                            {item.notes ? (
                              <p className="m-0 text-xs text-text-muted">{item.notes}</p>
                            ) : null}
                          </div>
                          <div className="ui-flex ui-items-center ui-gap-2 text-xs text-text-muted shrink-0">
                            <CalendarClock size={14} aria-hidden="true" />
                            <span>{formatPrepOffsetLabel(item.due_offset_days)}</span>
                            {resolvedIso ? (
                              <Badge tone="neutral">{formatEventDateTime(resolvedIso)}</Badge>
                            ) : null}
                          </div>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ) : null}
          </>
        )}
      </form>
    </Modal>
  );
}
