import { useState, type FormEvent, type RefObject } from "react";
import { useNavigate } from "react-router-dom";
import { Copy } from "lucide-react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/FormFields";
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
  onClose,
}: {
  source: CloneSourceEvent;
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
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const durationLabel = formatDurationLabel(source.starts_at, source.ends_at);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);

    const errs: Record<string, string> = {};
    const trimmedTitle = title.trim();
    if (title.includes("\0")) {
      errs.title = "Tiêu đề chứa ký tự không hợp lệ.";
    } else if (trimmedTitle.length > 0) {
      const charCount = countChars(trimmedTitle);
      if (charCount < 3 || charCount > 200) {
        errs.title = "Tiêu đề phải từ 3 đến 200 ký tự.";
      }
    }

    const startsAtIso = toIsoUtcOrNull(startsAt, tz);
    if (!startsAt.trim()) {
      errs.starts_at = "Vui lòng chọn thời gian bắt đầu mới.";
    } else if (!startsAtIso) {
      errs.starts_at = "Thời gian bắt đầu không hợp lệ trong múi giờ sự kiện.";
    } else if (new Date(startsAtIso).getTime() <= Date.now()) {
      errs.starts_at = "Thời gian bắt đầu phải ở tương lai.";
    }

    let endsAtIso: string | null = null;
    if (endsAt.trim() !== "") {
      endsAtIso = toIsoUtcOrNull(endsAt, tz);
      if (!endsAtIso) {
        errs.ends_at = "Thời gian kết thúc không hợp lệ trong múi giờ sự kiện.";
      } else if (
        startsAtIso &&
        new Date(endsAtIso).getTime() <= new Date(startsAtIso).getTime()
      ) {
        errs.ends_at = "Thời gian kết thúc phải sau thời gian bắt đầu.";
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
      title="Nhân bản sự kiện"
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Hủy
          </Button>
          <Button type="submit" form="clone-event-form" loading={submitting}>
            <Copy size={14} aria-hidden="true" />
            Tạo bản sao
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
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <Alert tone="info">
          Bản sao mới sẽ được tạo ở trạng thái <strong>Bản nháp</strong> với bộ
          đếm đăng ký đặt lại về 0 và không sao chép danh sách người tham dự hay
          diễn giả cũ.
        </Alert>

        <TextInput
          id="clone-ev-title"
          name="title"
          label="Tên sự kiện bản sao"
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
          hint="Để trống sẽ tự đặt tên kèm (Bản sao)."
        />

        <TextInput
          id="clone-ev-starts-at"
          name="starts_at"
          type="datetime-local"
          step="any"
          required
          label="Thời gian bắt đầu mới"
          disabled={submitting}
          value={startsAt}
          onChange={(e) => {
            setStartsAt(e.target.value);
            if (fieldErrors.starts_at) {
              setFieldErrors((prev) => ({ ...prev, starts_at: "" }));
            }
          }}
          error={fieldErrors.starts_at || undefined}
          hint={`Theo múi giờ sự kiện gốc (${tz}).`}
        />

        <TextInput
          id="clone-ev-ends-at"
          name="ends_at"
          type="datetime-local"
          step="any"
          label="Thời gian kết thúc mới (tùy chọn)"
          disabled={submitting}
          value={endsAt}
          onChange={(e) => {
            setEndsAt(e.target.value);
            if (fieldErrors.ends_at) {
              setFieldErrors((prev) => ({ ...prev, ends_at: "" }));
            }
          }}
          error={fieldErrors.ends_at || undefined}
          hint={`Để trống để giữ nguyên thời lượng gốc (${durationLabel}). Các mốc hạn đăng ký và diễn giả sẽ tự dịch chuyển tương ứng.`}
        />
      </form>
    </Modal>
  );
}

export function CloneEventModal({
  open,
  source,
  onClose,
  returnFocusRef,
}: {
  open: boolean;
  source: CloneSourceEvent | null;
  onClose: () => void;
  returnFocusRef?: RefObject<HTMLElement | null>;
}) {
  const handleClose = () => {
    onClose();
    if (returnFocusRef) {
      window.setTimeout(() => returnFocusRef.current?.focus(), 0);
    }
  };

  if (!open || !source) return null;
  return <CloneEventModalInner key={source.id} source={source} onClose={handleClose} />;
}
