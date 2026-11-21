import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { Check, Copy, Save } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { TextareaField, TextInput } from '../ui/FormFields';
import { parseTagsInput, validateRegistrationReason } from '../../lib/validation';
import type { SubmissionPayload } from '../../types/api';

interface DraftState {
  topic_title: string;
  topic_description: string;
  tagsRaw: string;
  estimated_duration_minutes: string;
  speaker_bio: string;
  speaker_share_slides: boolean;
  attendee_fallback_requested: boolean;
  attendee_fallback_reason: string;
  notes_to_admin: string;
}

const EMPTY_DRAFT: DraftState = {
  topic_title: '', topic_description: '', tagsRaw: '', estimated_duration_minutes: '',
  speaker_bio: '', speaker_share_slides: false, attendee_fallback_requested: false,
  attendee_fallback_reason: '', notes_to_admin: '',
};

function formatDeadline(value: string | null): string {
  if (!value) return 'khi sự kiện bắt đầu';
  return new Intl.DateTimeFormat('en-US', {
    timeZone: 'Asia/Ho_Chi_Minh', day: '2-digit', month: '2-digit', year: 'numeric',
    hour: '2-digit', minute: '2-digit', hour12: false,
  }).format(new Date(value));
}

function firstErrorId(errors: Record<string, string>): string | undefined {
  return Object.keys(errors)[0];
}

export function SpeakerWizardStepper({
  eventId, userId, deadline, windowOpen, registrationOpen, submitting, formError, fieldErrors, onSubmit, onCancel,
}: {
  eventId: string;
  userId: string;
  deadline: string | null;
  windowOpen: boolean;
  registrationOpen: boolean;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onSubmit: (payload: SubmissionPayload) => Promise<boolean>;
  onCancel: () => void;
}) {
  const storageKey = `fcaj:speaker-draft:${eventId}:${userId}`;
  const [step, setStep] = useState(1);
  const [draft, setDraft] = useState<DraftState>(() => {
    try {
      const stored = localStorage.getItem(storageKey);
      return stored ? { ...EMPTY_DRAFT, ...JSON.parse(stored) as Partial<DraftState> } : EMPTY_DRAFT;
    } catch { return EMPTY_DRAFT; }
  });
  const [localErrors, setLocalErrors] = useState<Record<string, string>>({});
  const [saveStatus, setSaveStatus] = useState('');
  const [saveFailed, setSaveFailed] = useState(false);
  const [consent, setConsent] = useState(false);
  const [attemptedSubmit, setAttemptedSubmit] = useState(false);
  const isClosed = !windowOpen;

  const update = <K extends keyof DraftState>(key: K, value: DraftState[K]) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setLocalErrors((current) => { const next = { ...current }; delete next[key]; return next; });
  };

  const saveDraft = () => {
    try {
      localStorage.setItem(storageKey, JSON.stringify(draft));
      const time = new Intl.DateTimeFormat('en-US', {
        timeZone: 'Asia/Ho_Chi_Minh', hour: '2-digit', minute: '2-digit', hour12: false,
      }).format(new Date());
      setSaveStatus(`Đã lưu nháp lúc ${time} GMT+7`);
      setSaveFailed(false);
    } catch {
      setSaveStatus('Không thể lưu nháp trên thiết bị này. Hãy sao chép nội dung trước khi rời trang.');
      setSaveFailed(true);
    }
  };

  useEffect(() => {
    const timer = window.setTimeout(saveDraft, 150);
    return () => window.clearTimeout(timer);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);

  const parsedTags = useMemo(() => parseTagsInput(draft.tagsRaw), [draft.tagsRaw]);
  const validate = (targetStep = step): Record<string, string> => {
    const errors: Record<string, string> = {};
    if (targetStep === 1 || targetStep === 3) {
      if (draft.topic_title.trim().length < 3 || draft.topic_title.trim().length > 200) errors.topic_title = 'Tên chủ đề cần từ 3 đến 200 ký tự.';
      if (draft.topic_description.trim().length > 5000) errors.topic_description = 'Mô tả chủ đề tối đa 5000 ký tự.';
      if (parsedTags.error) errors.tagsRaw = parsedTags.error;
      const duration = Number(draft.estimated_duration_minutes);
      if (draft.estimated_duration_minutes && (!Number.isInteger(duration) || duration < 5 || duration > 480)) errors.estimated_duration_minutes = 'Thời lượng phải từ 5 đến 480 phút.';
    }
    if (targetStep === 2 || targetStep === 3) {
      if (draft.speaker_bio.trim().length > 2000) errors.speaker_bio = 'Hồ sơ diễn giả tối đa 2000 ký tự.';
      if (draft.attendee_fallback_requested) {
        const fallbackError = validateRegistrationReason(draft.attendee_fallback_reason);
        if (fallbackError) errors.attendee_fallback_reason = fallbackError;
      }
    }
    if ((targetStep === 3) && draft.notes_to_admin.trim().length > 2000) errors.notes_to_admin = 'Ghi chú tối đa 2000 ký tự.';
    if (targetStep === 3 && !consent) errors.consent = 'Bạn cần xác nhận trước khi gửi đề xuất.';
    return errors;
  };

  const continueStep = () => {
    const errors = validate(step);
    setLocalErrors(errors);
    const first = firstErrorId(errors);
    if (first) { document.getElementById(first)?.focus(); return; }
    setStep((current) => Math.min(3, current + 1));
    window.scrollTo({ top: 0, behavior: 'smooth' });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setAttemptedSubmit(true);
    const errors = validate(3);
    setLocalErrors(errors);
    const first = firstErrorId(errors);
    if (first) { setStep(first === 'notes_to_admin' || first === 'consent' ? 3 : first.startsWith('topic') || first === 'tagsRaw' || first === 'estimated_duration_minutes' ? 1 : 2); window.setTimeout(() => document.getElementById(first)?.focus()); return; }
    if (isClosed) return;
    const submitted = await onSubmit({
      topic_title: draft.topic_title.trim(),
      topic_description: draft.topic_description.trim() || null,
      tags: parsedTags.tags,
      estimated_duration_minutes: draft.estimated_duration_minutes ? Number(draft.estimated_duration_minutes) : null,
      speaker_bio: draft.speaker_bio.trim() || null,
      speaker_share_slides: draft.speaker_share_slides,
      attendee_fallback_requested: draft.attendee_fallback_requested,
      attendee_fallback_reason: draft.attendee_fallback_requested ? draft.attendee_fallback_reason.trim() : null,
      notes_to_admin: draft.notes_to_admin.trim() || null,
    });
    if (submitted) localStorage.removeItem(storageKey);
  };

  const copyDraft = async () => {
    const text = [draft.topic_title, draft.topic_description, draft.speaker_bio, draft.tagsRaw, draft.notes_to_admin].filter(Boolean).join('\n\n');
    try { await navigator.clipboard.writeText(text); setSaveStatus('Đã sao chép nháp.'); } catch { setSaveStatus('Không thể sao chép tự động. Hãy chọn và sao chép nội dung trong biểu mẫu.'); }
  };

  const errors = { ...fieldErrors, ...localErrors };
  return (
    <form className="ui-flex ui-flex-col ui-gap-6" onSubmit={submit} noValidate>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 border-b border-border-hairline pb-5">
        <div>
          <p className="ui-m-0 font-mono text-sm font-medium tabular-nums">Bước {step}/3</p>
          <h2 className="ui-mt-2 ui-m-0 text-lg font-semibold text-text-strong">
            {step === 1 ? 'Nội dung bài nói' : step === 2 ? 'Hồ sơ diễn giả' : 'Xác nhận'}
          </h2>
        </div>
        <Button variant="outline" size="sm" onClick={saveDraft}><Save className="size-ext-16" aria-hidden="true" />Lưu nháp</Button>
      </div>

      <p className="ui-m-0 font-mono text-sm tabular-nums text-text-muted">
        {deadline ? `Nhận đề xuất đến ${formatDeadline(deadline)} GMT+7` : 'Nhận đề xuất đến khi sự kiện bắt đầu.'}
      </p>
      {isClosed ? <Alert tone="destructive">Đợt nhận đề xuất đã đóng. Bạn vẫn có thể đọc và sao chép bản nháp.</Alert> : null}
      {formError ? <Alert tone="destructive">{formError}</Alert> : null}
      <p className={`ui-m-0 text-sm ${saveFailed ? 'text-status-error-text' : 'text-text-muted'}`} role="status" aria-live="polite">{saveStatus}</p>
      {saveFailed ? <Button variant="outline" size="sm" className="self-start" onClick={() => void copyDraft()}><Copy className="size-ext-16" aria-hidden="true" />Sao chép nháp</Button> : null}

      {step === 1 ? (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <TextInput id="topic_title" label="Tiêu đề chủ đề" required value={draft.topic_title} onBlur={() => setLocalErrors(validate(1))} onChange={(event) => update('topic_title', event.target.value)} error={errors.topic_title} />
          <TextareaField id="topic_description" label="Mô tả nội dung bài chia sẻ" rows={7} maxLength={5000} value={draft.topic_description} onChange={(event) => update('topic_description', event.target.value)} error={errors.topic_description} />
          <TextInput id="tagsRaw" label="Thẻ chủ đề" placeholder="cloud, ai, serverless" value={draft.tagsRaw} onChange={(event) => update('tagsRaw', event.target.value)} error={errors.tagsRaw} />
          <TextInput id="estimated_duration_minutes" type="number" min={5} max={480} label="Thời lượng dự kiến (phút)" value={draft.estimated_duration_minutes} onChange={(event) => update('estimated_duration_minutes', event.target.value)} error={errors.estimated_duration_minutes} />
        </div>
      ) : step === 2 ? (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <TextareaField id="speaker_bio" label="Giới thiệu diễn giả" rows={6} maxLength={2000} value={draft.speaker_bio} onChange={(event) => update('speaker_bio', event.target.value)} error={errors.speaker_bio} />
          <Card compact className="ui-flex ui-flex-col ui-gap-4">
            <div className="ui-flex ui-items-start ui-gap-3"><Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="speaker_share_slides" checked={draft.speaker_share_slides} onChange={(event) => update('speaker_share_slides', event.target.checked)} /><Label htmlFor="speaker_share_slides">Cho phép chia sẻ slide với người tham dự đã xác nhận</Label></div>
            <div className="ui-flex ui-items-start ui-gap-3"><Input type="checkbox" className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary" id="attendee_fallback_requested" checked={draft.attendee_fallback_requested} disabled={!registrationOpen} onChange={(event) => update('attendee_fallback_requested', event.target.checked)} /><Label htmlFor="attendee_fallback_requested">Đăng ký tham dự dự phòng nếu bài nói của tôi bị từ chối</Label></div>
            {!registrationOpen ? <p className="ui-m-0 text-sm text-text-muted">Cổng đăng ký tham dự đã đóng nên không thể chọn dự phòng.</p> : null}
            {draft.attendee_fallback_requested ? <TextareaField id="attendee_fallback_reason" label="Lý do tham dự dự phòng" required rows={3} value={draft.attendee_fallback_reason} onChange={(event) => update('attendee_fallback_reason', event.target.value)} error={errors.attendee_fallback_reason} /> : null}
          </Card>
        </div>
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-4">
          <Card compact className="ui-flex ui-flex-col ui-gap-3">
            <p className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-medium"><Check className="size-ext-16" aria-hidden="true" />Kiểm tra trước khi gửi</p>
            <dl className="ui-m-0 grid ui-gap-3 text-sm">
              <div><dt className="font-medium">Chủ đề</dt><dd className="ui-m-0 break-words text-text-muted">{draft.topic_title || 'Chưa nhập'}</dd></div>
              <div><dt className="font-medium">Mô tả</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.topic_description || 'Không có'}</dd></div>
              <div><dt className="font-medium">Thẻ</dt><dd className="ui-m-0 break-words text-text-muted">{parsedTags.tags.join(', ') || 'Không có'}</dd></div>
              <div><dt className="font-medium">Thời lượng</dt><dd className="ui-m-0 text-text-muted">{draft.estimated_duration_minutes ? `${draft.estimated_duration_minutes} phút` : 'Chưa chọn'}</dd></div>
              <div><dt className="font-medium">Hồ sơ diễn giả</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.speaker_bio || 'Không có'}</dd></div>
              <div><dt className="font-medium">Chia sẻ slide</dt><dd className="ui-m-0 text-text-muted">{draft.speaker_share_slides ? 'Có' : 'Không'}</dd></div>
              <div><dt className="font-medium">Tham dự dự phòng</dt><dd className="ui-m-0 text-text-muted">{draft.attendee_fallback_requested ? `Có — ${draft.attendee_fallback_reason}` : 'Không'}</dd></div>
              <div><dt className="font-medium">Ghi chú cho ban tổ chức</dt><dd className="ui-m-0 whitespace-pre-wrap break-words text-text-muted">{draft.notes_to_admin || 'Không có'}</dd></div>
            </dl>
          </Card>
          <TextareaField id="notes_to_admin" label="Ghi chú cho ban tổ chức (không bắt buộc)" rows={4} maxLength={2000} value={draft.notes_to_admin} onChange={(event) => update('notes_to_admin', event.target.value)} error={errors.notes_to_admin} />
          <div className="ui-flex ui-flex-col ui-gap-1">
            <div className="ui-flex ui-items-start ui-gap-3">
              <Input
                type="checkbox"
                className="size-7 min-w-7 shrink-0 p-0 w-auto accent-action-primary"
                id="consent"
                checked={consent}
                aria-invalid={(attemptedSubmit && Boolean(errors.consent)) || undefined}
                aria-describedby={attemptedSubmit && errors.consent ? 'consent-error' : undefined}
                onChange={(event) => {
                  setConsent(event.target.checked);
                  setLocalErrors((current) => { const next = { ...current }; delete next.consent; return next; });
                }}
              />
              <Label htmlFor="consent">Tôi xác nhận nội dung trên là chính xác và đồng ý để ban tổ chức xét duyệt.</Label>
            </div>
            {attemptedSubmit && errors.consent ? <p id="consent-error" className="ui-m-0 text-sm font-medium text-status-error-text" role="alert">{errors.consent}</p> : null}
          </div>
        </div>
      )}

      <div className="ui-flex ui-flex-wrap ui-justify-between ui-gap-3 border-t border-border-hairline pt-5">
        <Button size="lg" variant="secondary" onClick={step === 1 ? onCancel : () => setStep((current) => current - 1)}>{step === 1 ? 'Hủy' : 'Quay lại'}</Button>
        {step < 3 ? <Button size="lg" onClick={continueStep}>Tiếp tục</Button> : <Button size="lg" type="submit" loading={submitting} disabled={isClosed} aria-disabled={isClosed || undefined}>Gửi đề xuất</Button>}
      </div>
    </form>
  );
}
