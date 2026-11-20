import { useState, type FormEvent } from 'react';
import { MarkdownEditorField } from '../ui/MarkdownEditorField';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import {
  countChars,
  parseTagsInput,
  REGISTRATION_REASON_MAX,
  validateRegistrationReason,
} from '../../lib/validation';
import type { SubmissionPayload } from '../../types/api';

export interface SubmissionFormInitialValues {
  topic_title: string;
  topic_description: string;
  speaker_bio: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  notes_to_admin: string;
  speaker_share_slides: boolean;
}

/** v1.7 attendee fallback options of the form (D5, D16). */
export interface SubmissionFallbackOptions {
  /** Current stored intent is `requested` (editing keeps it even after registration closes). */
  alreadyRequested: boolean;
  initialReason: string;
  /** `false` when the attendee registration window is known to be closed. */
  registrationOpen?: boolean;
}

function withoutFallbackError(errors: Record<string, string>): Record<string, string> {
  const next = { ...errors };
  delete next.attendee_fallback_reason;
  return next;
}

export function SubmissionForm({
  initialValues,
  submitLabel,
  submitting,
  formError,
  fieldErrors,
  onSubmit,
  onCancel,
  fallback,
  showSaveAsDefaultBio = false,
  defaultBioPrefilled = false,
}: {
  initialValues?: Partial<SubmissionFormInitialValues>;
  submitLabel: string;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onSubmit: (payload: SubmissionPayload) => Promise<void> | void;
  onCancel?: () => void;
  fallback?: SubmissionFallbackOptions;
  showSaveAsDefaultBio?: boolean;
  defaultBioPrefilled?: boolean;
}) {
  const [topicTitle, setTopicTitle] = useState(initialValues?.topic_title ?? '');
  const [topicDescription, setTopicDescription] = useState(initialValues?.topic_description ?? '');
  const [speakerBio, setSpeakerBio] = useState(initialValues?.speaker_bio ?? '');
  const [tagsRaw, setTagsRaw] = useState(initialValues?.tagsRaw ?? '');
  const [saveAsDefaultBio, setSaveAsDefaultBio] = useState(false);
  const [durationStr, setDurationStr] = useState(initialValues?.estimated_duration_minutes ?? '');
  const [notesToAdmin, setNotesToAdmin] = useState(initialValues?.notes_to_admin ?? '');
  const [speakerShareSlides, setSpeakerShareSlides] = useState(
    Boolean(initialValues?.speaker_share_slides),
  );
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});
  // Unchecked by default; checked only when the stored intent is already `requested`.
  const [fallbackRequested, setFallbackRequested] = useState(fallback?.alreadyRequested ?? false);
  const [fallbackReason, setFallbackReason] = useState(fallback?.initialReason ?? '');
  const fallbackLocked =
    Boolean(fallback) && fallback?.registrationOpen === false && !fallback.alreadyRequested;

  const mergedErrors = { ...fieldErrors, ...localErrors };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const errs: Record<string, string> = {};

    const cleanTitle = topicTitle.trim();
    if (cleanTitle.length < 3 || cleanTitle.length > 200) {
      errs.topic_title = 'Tên chủ đề cần từ 3 đến 200 ký tự.';
    }
    if (topicDescription.trim().length > 5000) {
      errs.topic_description = 'Mô tả chủ đề tối đa 5000 ký tự.';
    }
    if (speakerBio.trim().length > 2000) {
      errs.speaker_bio = 'Tiểu sử diễn giả tối đa 2000 ký tự.';
    }
    if (notesToAdmin.trim().length > 2000) {
      errs.notes_to_admin = 'Ghi chú cho ban tổ chức tối đa 2000 ký tự.';
    }

    const parsedTags = parseTagsInput(tagsRaw);
    if (parsedTags.error) {
      errs.tags = parsedTags.error;
    }

    let durationNum: number | null = null;
    if (durationStr.trim() !== '') {
      const parsed = Number(durationStr.trim());
      if (!Number.isInteger(parsed) || parsed < 5 || parsed > 480) {
        errs.estimated_duration_minutes = 'Thời lượng dự kiến phải là số nguyên từ 5 đến 480 phút.';
      } else {
        durationNum = parsed;
      }
    }

    if (fallback && fallbackRequested) {
      const reasonErr = validateRegistrationReason(fallbackReason);
      if (reasonErr) errs.attendee_fallback_reason = reasonErr;
    }

    setLocalErrors(errs);
    if (Object.keys(errs).length > 0) {
      return;
    }

    await onSubmit({
      topic_title: cleanTitle,
      topic_description: topicDescription.trim() || null,
      speaker_bio: speakerBio.trim() || null,
      tags: parsedTags.tags,
      estimated_duration_minutes: durationNum,
      notes_to_admin: notesToAdmin.trim() || null,
      speaker_share_slides: speakerShareSlides,
      ...(showSaveAsDefaultBio && saveAsDefaultBio && speakerBio.trim()
        ? { save_as_default_bio: true }
        : {}),
      ...(fallback
        ? {
            attendee_fallback_requested: fallbackRequested,
            attendee_fallback_reason: fallbackRequested ? fallbackReason.trim() : null,
          }
        : {}),
    });
  };

  return (
    <form className="form-stack" onSubmit={handleSubmit} noValidate>
      {formError ? <Alert tone="destructive">{formError}</Alert> : null}

      <TextInput
        id="topic_title"
        label="Tiêu đề chủ đề (Topic title)"
        required
        placeholder="VD: Thiết kế hệ thống chịu lỗi với Rust & Loco"
        value={topicTitle}
        onChange={(e) => setTopicTitle(e.target.value)}
        error={mergedErrors.topic_title}
        hint="Tối thiểu 3 ký tự, tối đa 200 ký tự."
      />

      <MarkdownEditorField
        id="topic_description"
        label="Mô tả nội dung bài chia sẻ"
        placeholder="Tóm tắt các ý chính, đối tượng hướng đến và giá trị người tham dự nhận được..."
        maxLength={5000}
        value={topicDescription}
        onChange={setTopicDescription}
        error={mergedErrors.topic_description}
        hint="Hỗ trợ Markdown cơ bản (**in đậm**, *in nghiêng*, danh sách, liên kết https://) — không hỗ trợ HTML hoặc chèn ảnh. Hiển thị công khai trên chương trình sự kiện sau khi được duyệt."
      />

      <TextareaField
        id="speaker_bio"
        label="Giới thiệu diễn giả (Bio)"
        placeholder="Kinh nghiệm chuyên môn, vai trò hiện tại hoặc các dự án bạn từng thực hiện..."
        value={speakerBio}
        onChange={(e) => setSpeakerBio(e.target.value)}
        error={mergedErrors.speaker_bio}
        hint={
          defaultBioPrefilled
            ? 'Đã điền sẵn từ hồ sơ diễn giả mặc định của bạn. Bạn có thể chỉnh riêng cho sự kiện này.'
            : 'Hiển thị công khai cạnh bài nói sau khi được duyệt.'
        }
      />

      {showSaveAsDefaultBio ? (
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={saveAsDefaultBio}
            disabled={!speakerBio.trim()}
            onChange={(e) => setSaveAsDefaultBio(e.target.checked)}
          />
          <span className="text-sm">
            Lưu tiểu sử này làm tiểu sử diễn giả mặc định cho các sự kiện sau
          </span>
        </label>
      ) : null}

      <div className="grid-2">
        <TextInput
          id="tags"
          label="Thẻ chủ đề (Tags)"
          placeholder="rust, architecture, cloud"
          value={tagsRaw}
          onChange={(e) => setTagsRaw(e.target.value)}
          error={mergedErrors.tags}
          hint="Ngăn cách bởi dấu phẩy, tối đa 10 thẻ (mỗi thẻ 2–50 ký tự)."
        />

        <TextInput
          id="estimated_duration_minutes"
          type="number"
          min={5}
          max={480}
          label="Thời lượng dự kiến (phút)"
          placeholder="30"
          value={durationStr}
          onChange={(e) => setDurationStr(e.target.value)}
          error={mergedErrors.estimated_duration_minutes}
          hint="Từ 5 đến 480 phút."
        />
      </div>

      <TextareaField
        id="notes_to_admin"
        label="Ghi chú riêng cho Ban tổ chức (tùy chọn)"
        placeholder="Yêu cầu thiết bị, khung giờ phù hợp, thông tin liên hệ thêm..."
        value={notesToAdmin}
        onChange={(e) => setNotesToAdmin(e.target.value)}
        error={mergedErrors.notes_to_admin}
        hint="Thông tin nội bộ, chỉ Admin xét duyệt xem được và không công khai."
      />

      <fieldset className="form-stack card card-compact" aria-describedby="share-slides-help">
        <legend className="font-semibold">Chia sẻ tài liệu trình bày (tùy chọn)</legend>
        <label className="checkbox-row">
          <input
            type="checkbox"
            id="speaker_share_slides"
            checked={speakerShareSlides}
            disabled={submitting}
            onChange={(e) => setSpeakerShareSlides(e.target.checked)}
          />
          <span>
            Cho phép chia sẻ tệp slide với người tham dự đã xác nhận sau khi sự kiện bắt đầu (cần
            Quản trị viên duyệt tệp)
          </span>
        </label>
        <p id="share-slides-help" className="text-xs text-subtle m-0">
          Mặc định tài liệu luôn riêng tư. Slide chỉ mở tải xuống cho người tham dự đã xác nhận khi
          cả diễn giả và Quản trị viên cùng đồng ý trên tệp đang hoạt động.
        </p>
      </fieldset>

      {fallback ? (
        <fieldset className="form-stack card card-compact" aria-describedby="fallback-help">
          <legend className="font-semibold">Dự phòng tham dự (tùy chọn)</legend>
          <label className="checkbox-row">
            <input
              type="checkbox"
              id="attendee_fallback_requested"
              checked={fallbackRequested}
              disabled={fallbackLocked || submitting}
              onChange={(e) => {
                setFallbackRequested(e.target.checked);
                if (!e.target.checked) {
                  setLocalErrors(withoutFallbackError);
                }
              }}
            />
            <span>
              Nếu đơn trình bày của tôi bị từ chối, tôi muốn tham dự sự kiện này với tư cách Người
              tham dự.
            </span>
          </label>
          <p id="fallback-help" className="text-xs text-subtle m-0">
            {fallbackLocked
              ? 'Đã quá hạn đăng ký tham dự nên không thể bật đăng ký dự phòng.'
              : 'Đây chỉ là nguyện vọng dự phòng: không tạo đơn tham dự và không giữ chỗ khi đơn trình bày đang chờ duyệt. Nếu đơn trình bày bị từ chối, hệ thống tạo đơn tham dự chờ Admin xét duyệt (hoặc đưa bạn vào danh sách chờ nếu sự kiện đã đủ chỗ). Nếu đơn trình bày được duyệt, dự phòng không được dùng.'}
          </p>
          {fallbackRequested ? (
            <TextareaField
              id="attendee_fallback_reason"
              label="Lý do tham gia sự kiện (cho đơn tham dự dự phòng)"
              required
              rows={3}
              value={fallbackReason}
              onChange={(e) => {
                setFallbackReason(e.target.value);
                if (localErrors.attendee_fallback_reason) {
                  setLocalErrors(withoutFallbackError);
                }
              }}
              error={mergedErrors.attendee_fallback_reason}
              hint={`${countChars(fallbackReason.trim())}/${REGISTRATION_REASON_MAX} ký tự (tối thiểu 10). Chỉ bạn và Quản trị viên xét duyệt xem được.`}
            />
          ) : null}
        </fieldset>
      ) : null}

      <div className="flex items-center justify-end gap-2 mt-2">
        {onCancel ? (
          <Button variant="secondary" onClick={onCancel} disabled={submitting}>
            Hủy
          </Button>
        ) : null}
        <Button type="submit" loading={submitting}>
          {submitLabel}
        </Button>
      </div>
    </form>
  );
}
