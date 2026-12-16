import { useId, useState, type FormEvent, type RefObject } from "react";
import { useNavigate } from "react-router-dom";
import { Copy } from "lucide-react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/FormFields";
import { Label } from "../ui/Label";
import { Modal } from "../ui/Modal";
import { cloneAdminEvent } from "../../lib/api";
import { extractFieldErrors, getFriendlyErrorMessage } from "../../lib/errors";
import {
  buildDefaultCloneTitle,
  DEFAULT_DISPLAY_TIME_ZONE,
  formatDurationLabel,
  suggestClonedStartsAt,
  toIsoUtcOrNull,
} from "../../lib/format";
import { countChars } from "../../lib/validation";
import type { CloneEventPayload, EventSummaryView } from "../../types/api";

export type CloneSourceEvent = Pick<
  EventSummaryView,
  "id" | "title" | "starts_at" | "ends_at" | "timezone"
>;

function focusFirstInvalidCloneField(errs: Record<string, string>) {
  const order: Array<[string, string]> = [
    ["title", "clone-ev-title"],
    ["starts_at", "clone-ev-starts-at"],
    ["ends_at", "clone-ev-ends-at"],
  ];
  for (const [key, domId] of order) {
    if (errs[key]) {
      document.getElementById(domId)?.focus();
      break;
    }
  }
}

function CloneEventModalInner({
  source,
  staleNotice,
  confirmDisabled,
  fallbackFocusRef,
  onClose,
}: {
  source: CloneSourceEvent;
  staleNotice?: string | null;
  confirmDisabled?: boolean;
  fallbackFocusRef?: RefObject<HTMLElement | null>;
  onClose: () => void;
}) {
  const navigate = useNavigate();
  const tz = source.timezone || DEFAULT_DISPLAY_TIME_ZONE;

  const [title, setTitle] = useState(() =>
    buildDefaultCloneTitle(source.title),
  );
  const [startsAt, setStartsAt] = useState(() =>
    suggestClonedStartsAt(source.starts_at, tz),
  );
  const [endsAt, setEndsAt] = useState("");
  const [includePrepChecklist, setIncludePrepChecklist] = useState(true);
  const [includeVolunteerRoles, setIncludeVolunteerRoles] = useState(true);
  const [includeSponsors, setIncludeSponsors] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const prepCheckboxId = useId();
  const volunteerCheckboxId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const durationLabel = formatDurationLabel(source.starts_at, source.ends_at);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);

    const errs: Record<string, string> = {};
    const trimmedTitle = title.trim();
    if (title.includes("\0")) {
      errs.title = "Title contains invalid characters.";
    } else if (trimmedTitle.length > 0) {
      const charCount = countChars(trimmedTitle);
      if (charCount < 3 || charCount > 200) {
        errs.title = "Title must be 3 to 200 characters.";
      }
    }

    const startsAtIso = toIsoUtcOrNull(startsAt, tz);
    if (!startsAt.trim()) {
      errs.starts_at = "Select a new start time.";
    } else if (!startsAtIso) {
      errs.starts_at = "Start time is invalid in the event time zone.";
    } else if (new Date(startsAtIso).getTime() <= Date.now()) {
      errs.starts_at = "Start time must be in the future.";
    }

    let endsAtIso: string | null = null;
    if (endsAt.trim() !== "") {
      endsAtIso = toIsoUtcOrNull(endsAt, tz);
      if (!endsAtIso) {
        errs.ends_at = "End time is invalid in the event time zone.";
      } else if (
        startsAtIso &&
        new Date(endsAtIso).getTime() <= new Date(startsAtIso).getTime()
      ) {
        errs.ends_at = "End time must be after the start time.";
      }
    }

    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) {
      focusFirstInvalidCloneField(errs);
      return;
    }

    const payload: CloneEventPayload = {
      starts_at: startsAtIso!,
      ...(trimmedTitle ? { title: trimmedTitle } : {}),
      ...(endsAtIso ? { ends_at: endsAtIso } : {}),
      include_prep_checklist: includePrepChecklist,
      include_volunteer_roles: includeVolunteerRoles,
      ...(includeSponsors ? { include_sponsors: true } : {}),
    };

    setSubmitting(true);
    try {
      const cloned = await cloneAdminEvent(source.id, payload);
      onClose();
      navigate(`/admin/events/${encodeURIComponent(cloned.id)}/edit`);
    } catch (err) {
      const apiFieldErrors = extractFieldErrors(err);
      setFieldErrors(apiFieldErrors);
      setFormError(getFriendlyErrorMessage(err));
      focusFirstInvalidCloneField(apiFieldErrors);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open
      title="Duplicate event"
      onClose={() => !submitting && onClose()}
      fallbackFocusRef={fallbackFocusRef}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form="clone-event-form" loading={submitting} disabled={submitting || Boolean(confirmDisabled)}>
            <Copy size={14} aria-hidden="true" />
            Create copy
          </Button>
        </>
      }
    >
      <form
        id="clone-event-form"
        className="form-stack"
        onSubmit={handleSubmit}
        noValidate
      >
        {staleNotice ? <Alert tone="warning">{staleNotice}</Alert> : null}
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <Alert tone="info">
          The new copy is created as a <strong>Draft</strong> with registration
          counters reset to 0, and the old attendee and speaker lists are not
          copied.
        </Alert>

        <TextInput
          id="clone-ev-title"
          name="title"
          label="Copy event name"
          maxLength={200}
          autoFocus
          disabled={submitting}
          value={title}
          onChange={(e) => {
            setTitle(e.target.value);
            if (fieldErrors.title) {
              setFieldErrors((prev) => ({ ...prev, title: "" }));
            }
          }}
          error={fieldErrors.title || undefined}
          hint="Leave blank to name it automatically with (Copy)."
        />

        <TextInput
          id="clone-ev-starts-at"
          name="starts_at"
          type="datetime-local"
          step="any"
          required
          label="New start time"
          disabled={submitting}
          value={startsAt}
          onChange={(e) => {
            setStartsAt(e.target.value);
            if (fieldErrors.starts_at) {
              setFieldErrors((prev) => ({ ...prev, starts_at: "" }));
            }
          }}
          error={fieldErrors.starts_at || undefined}
          hint={`In the original event time zone (${tz}).`}
        />

        <TextInput
          id="clone-ev-ends-at"
          name="ends_at"
          type="datetime-local"
          step="any"
          label="New end time (optional)"
          disabled={submitting}
          value={endsAt}
          onChange={(e) => {
            setEndsAt(e.target.value);
            if (fieldErrors.ends_at) {
              setFieldErrors((prev) => ({ ...prev, ends_at: "" }));
            }
          }}
          error={fieldErrors.ends_at || undefined}
          hint={`Leave blank to keep the original duration (${durationLabel}). Registration and speaker deadlines shift accordingly.`}
        />
        <div className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
          <input
            type="checkbox"
            id={prepCheckboxId}
            className="mt-0.5 size-5 min-w-5 shrink-0 cursor-pointer accent-action-primary"
            checked={includePrepChecklist}
            disabled={submitting}
            onChange={(e) => setIncludePrepChecklist(e.target.checked)}
          />
          <div className="ui-flex-col ui-gap-1">
            <label htmlFor={prepCheckboxId} className="text-sm font-medium text-text-strong cursor-pointer">
              Copy prep checklist (with shifted due dates)
            </label>
            <p className="m-0 text-xs text-text-muted">
              Clones internal organizer prep tasks as fresh &ldquo;To do&rdquo; items and shifts their
              due dates relative to the new event start time.
            </p>
          </div>
        </div>

        <div className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-subtle p-3">
          <input
            type="checkbox"
            id={volunteerCheckboxId}
            className="mt-0.5 size-5 min-w-5 shrink-0 cursor-pointer accent-action-primary"
            checked={includeVolunteerRoles}
            disabled={submitting}
            onChange={(e) => setIncludeVolunteerRoles(e.target.checked)}
          />
          <div className="ui-flex-col ui-gap-1">
            <label htmlFor={volunteerCheckboxId} className="text-sm font-medium text-text-strong cursor-pointer">
              Copy volunteer roles
            </label>
            <p className="m-0 text-xs text-text-muted">
              Clones defined volunteer role titles, descriptions, and slot capacities with applicant counts reset to 0.
            </p>
          </div>
        </div>

        <div className="ui-flex ui-items-center ui-gap-2.5">
          <input
            id="clone-ev-include-sponsors"
            type="checkbox"
            checked={includeSponsors}
            disabled={submitting}
            onChange={(e) => setIncludeSponsors(e.target.checked)}
            className="size-5 shrink-0 cursor-pointer accent-action-primary disabled:cursor-not-allowed"
          />
          <Label htmlFor="clone-ev-include-sponsors">Copy event sponsors</Label>
        </div>
      </form>
    </Modal>
  );
}

export function CloneEventModal({
  open,
  source,
  staleNotice,
  confirmDisabled = false,
  onClose,
  returnFocusRef,
  fallbackFocusRef,
}: {
  open: boolean;
  source: CloneSourceEvent | null;
  staleNotice?: string | null;
  confirmDisabled?: boolean;
  onClose: () => void;
  returnFocusRef?: RefObject<HTMLElement | null>;
  fallbackFocusRef?: RefObject<HTMLElement | null>;
}) {
  const handleClose = () => {
    onClose();
    window.setTimeout(() => {
      if (returnFocusRef?.current?.isConnected) {
        returnFocusRef.current.focus();
      } else if (fallbackFocusRef?.current?.isConnected) {
        fallbackFocusRef.current.focus();
      }
    }, 0);
  };

  if (!open || !source) return null;
  return (
    <CloneEventModalInner
      key={source.id}
      source={source}
      staleNotice={staleNotice}
      confirmDisabled={confirmDisabled}
      fallbackFocusRef={fallbackFocusRef}
      onClose={handleClose}
    />
  );
}
