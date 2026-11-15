import { useState, type FormEvent } from 'react';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { parseTagsInput } from '../../lib/validation';
import type { SubmissionPayload } from '../../types/api';

export interface SubmissionFormInitialValues {
  topic_title: string;
  topic_description: string;
  speaker_bio: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  notes_to_admin: string;
}

export function SubmissionForm({
  initialValues,
  submitLabel,
  submitting,
  formError,
  fieldErrors,
  onSubmit,
  onCancel,
}: {
  initialValues?: Partial<SubmissionFormInitialValues>;
  submitLabel: string;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onSubmit: (payload: SubmissionPayload) => Promise<void> | void;
  onCancel?: () => void;
}) {
  const [topicTitle, setTopicTitle] = useState(initialValues?.topic_title ?? '');
  const [topicDescription, setTopicDescription] = useState(initialValues?.topic_description ?? '');
  const [speakerBio, setSpeakerBio] = useState(initialValues?.speaker_bio ?? '');
  const [tagsRaw, setTagsRaw] = useState(initialValues?.tagsRaw ?? '');
  const [durationStr, setDurationStr] = useState(initialValues?.estimated_duration_minutes ?? '');
  const [notesToAdmin, setNotesToAdmin] = useState(initialValues?.notes_to_admin ?? '');
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});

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

      <TextareaField
        id="topic_description"
        label="Mô tả nội dung bài chia sẻ"
        placeholder="Tóm tắt các ý chính, đối tượng hướng đến và giá trị người tham dự nhận được..."
        value={topicDescription}
        onChange={(e) => setTopicDescription(e.target.value)}
        error={mergedErrors.topic_description}
        hint="Hiển thị công khai trên chương trình sự kiện sau khi được duyệt."
      />

      <TextareaField
        id="speaker_bio"
        label="Giới thiệu diễn giả (Bio)"
        placeholder="Kinh nghiệm chuyên môn, vai trò hiện tại hoặc các dự án bạn từng thực hiện..."
        value={speakerBio}
        onChange={(e) => setSpeakerBio(e.target.value)}
        error={mergedErrors.speaker_bio}
        hint="Hiển thị công khai cạnh bài nói sau khi được duyệt."
      />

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
