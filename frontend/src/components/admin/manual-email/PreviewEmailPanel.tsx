import type { RefObject } from 'react';
import { Eye, MailCheck } from 'lucide-react';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { Badge, Card } from '../../ui/Card';
import { Field, SelectField, TextInput } from '../../ui/FormFields';
import { validateEmail } from '../../../lib/validation';
import type { LocationType, ManualEmailType } from '../../../types/api';
import { EmailTypeOptgroups } from './EmailTypeOptgroups';
import { SearchableEntityPicker } from './SearchableEntityPicker';
import type { ManualEmailModalController } from './useManualEmailModal';

export function PreviewEmailPanel({
  controller: c,
  testEmailRef,
}: {
  controller: ManualEmailModalController;
  testEmailRef: RefObject<HTMLInputElement | null>;
}) {
  return (
    <div role="tabpanel" className="flex flex-col gap-4">
      <Alert tone="info" title="Chế độ xem trước &amp; gửi thử an toàn">
        Không tạo bản ghi thật vào hàng đợi hay làm lộ liên kết nội bộ/mã xác thực thật. Email gửi
        thử luôn gắn tiền tố <strong>[THỬ NGHIỆM]</strong>.
      </Alert>

      <div className="filter-grid-compact">
        <SelectField
          id={`${c.baseId}-preview-type`}
          label="Mẫu email cần kiểm thử"
          value={c.previewEmailType}
          onChange={(e) => {
            c.setPreviewEmailType(e.target.value as ManualEmailType);
            c.setPreviewError(null);
            c.setTestSendError(null);
          }}
        >
          <EmailTypeOptgroups includePreviewOnly />
        </SelectField>

        <TextInput
          id={`${c.baseId}-preview-recipient-name`}
          label="Tên người nhận giả lập"
          placeholder="Nguyễn Văn An"
          value={c.previewRecipientName}
          onChange={(e) => c.setPreviewRecipientName(e.target.value)}
        />
      </div>

      {c.previewSpec.requiresEvent ? (
        <SearchableEntityPicker
          id={`${c.baseId}-preview-event`}
          label="Ngữ cảnh sự kiện (tùy chọn)"
          searchPlaceholder="Chọn sự kiện thật để dựng dữ liệu mẫu..."
          emptyHint="Không tìm thấy sự kiện phù hợp."
          selected={c.previewEvent}
          onSelect={c.setPreviewEvent}
          fetchItems={c.fetchEvents}
          renderTitle={(ev) => ev.title}
          renderSubtitle={(ev) =>
            ev.status ? `ID: ${ev.id} • Trạng thái: ${ev.status}` : `ID: ${ev.id}`
          }
        />
      ) : null}

      {c.previewSpec.hasDecisionVariant ||
        c.previewSpec.hasLocationVariant ||
        c.previewSpec.hasFallbackVariant ||
        c.previewSpec.hasTopicVariant ||
        c.previewSpec.hasOutcomeVariant ? (
        <Card compact>
          <div className="flex flex-col gap-3">
            <span className="field-label m-0">Biến thể hiển thị mẫu</span>
            <div className="filter-grid-compact">
              {c.previewSpec.hasDecisionVariant ? (
                <SelectField
                  id={`${c.baseId}-var-decision`}
                  label="Quyết định xét duyệt"
                  value={c.variantDecision}
                  onChange={(e) =>
                    c.setVariantDecision(e.target.value as 'approved' | 'rejected')
                  }
                >
                  <option value="approved">Chấp nhận (approved)</option>
                  <option value="rejected">Từ chối (rejected)</option>
                </SelectField>
              ) : null}

              {c.previewSpec.hasLocationVariant ? (
                <SelectField
                  id={`${c.baseId}-var-location`}
                  label="Hình thức tổ chức"
                  value={c.variantLocationType}
                  onChange={(e) => c.setVariantLocationType(e.target.value as LocationType)}
                >
                  <option value="in_person">Trực tiếp (in_person)</option>
                  <option value="online">Trực tuyến (online)</option>
                  <option value="hybrid">Kết hợp (hybrid)</option>
                </SelectField>
              ) : null}

              {c.previewSpec.hasTopicVariant ? (
                <TextInput
                  id={`${c.baseId}-var-topic`}
                  label="Tiêu đề chủ đề mẫu"
                  value={c.variantTopicTitle}
                  onChange={(e) => c.setVariantTopicTitle(e.target.value)}
                />
              ) : null}

              {c.previewSpec.hasOutcomeVariant ? (
                <TextInput
                  id={`${c.baseId}-var-outcome`}
                  label="Mã lý do dự phòng (outcome_reason)"
                  value={c.variantOutcomeReason}
                  onChange={(e) => c.setVariantOutcomeReason(e.target.value)}
                />
              ) : null}
            </div>

            {c.previewSpec.hasFallbackVariant ? (
              <label className="flex items-center gap-2 text-sm cursor-pointer">
                <input
                  type="checkbox"
                  checked={c.variantFallbackSource}
                  onChange={(e) => c.setVariantFallbackSource(e.target.checked)}
                />
                <span>Đơn phát sinh từ suất tham dự dự phòng của diễn giả (fallback_source)</span>
              </label>
            ) : null}
          </div>
        </Card>
      ) : null}

      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Button
          type="button"
          variant="outline"
          loading={c.previewLoading}
          onClick={() => void c.handlePreview()}
        >
          <Eye size={14} aria-hidden="true" />
          Xem trước mẫu
        </Button>
        {c.previewResult ? <Badge tone="neutral">{c.previewResult.family}</Badge> : null}
      </div>

      {c.previewError ? (
        <Alert tone="destructive" title="Không thể dựng bản xem trước">
          {c.previewError}
        </Alert>
      ) : null}

      {c.previewResult ? (
        <div className="flex flex-col gap-3">
          <div>
            <div className="field-label mb-1">Tiêu đề email (Subject)</div>
            <pre className="code-preview-block">
              <code>{c.previewResult.subject}</code>
            </pre>
          </div>

          <div className="tabs" role="tablist" aria-label="Định dạng nội dung xem trước">
            <button
              type="button"
              role="tab"
              aria-selected={c.previewTab === 'text'}
              className={`tab-btn ${c.previewTab === 'text' ? 'active' : ''}`}
              onClick={() => c.setPreviewTab('text')}
            >
              Nội dung văn bản (text.t)
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={c.previewTab === 'html'}
              className={`tab-btn ${c.previewTab === 'html' ? 'active' : ''}`}
              onClick={() => c.setPreviewTab('html')}
            >
              Mã nguồn HTML (html.t)
            </button>
          </div>

          <div role="tabpanel">
            <pre className="code-preview-block">
              <code>{c.previewTab === 'text' ? c.previewResult.text : c.previewResult.html}</code>
            </pre>
          </div>
        </div>
      ) : null}

      <Card compact>
        <div className="flex flex-col gap-3">
          {c.testSendSuccess ? (
            <Alert tone="success" title="Đã gửi email thử nghiệm">
              {c.testSendSuccess}
            </Alert>
          ) : null}
          {c.testSendError ? (
            <Alert tone="destructive" title="Không thể gửi email thử nghiệm">
              {c.testSendError}
            </Alert>
          ) : null}

          <div className="flex flex-wrap items-end gap-3">
            <div className="flex-1">
              <Field
                id={`${c.baseId}-test-to-email`}
                label="Email nhận bản thử nghiệm [THỬ NGHIỆM]"
                hint="Để trống sẽ gửi về email quản trị viên hiện tại. Trong production chỉ cho phép địa chỉ Admin đang hoạt động."
                error={c.testEmailError ?? undefined}
              >
                <input
                  ref={testEmailRef}
                  id={`${c.baseId}-test-to-email`}
                  type="email"
                  className={`input ${c.testEmailError ? 'input-error' : ''}`.trim()}
                  placeholder="admin@example.com"
                  aria-invalid={Boolean(c.testEmailError) || undefined}
                  aria-describedby={
                    c.testEmailError
                      ? `${c.baseId}-test-to-email-error`
                      : `${c.baseId}-test-to-email-hint`
                  }
                  value={c.testToEmail}
                  onChange={(e) => {
                    c.setTestToEmail(e.target.value);
                    if (c.testEmailError) c.setTestEmailError(null);
                    if (c.testSendError) c.setTestSendError(null);
                  }}
                  onBlur={() => {
                    const trimmed = c.testToEmail.trim();
                    if (trimmed) c.setTestEmailError(validateEmail(trimmed));
                  }}
                />
              </Field>
            </div>
            <Button
              type="button"
              variant="primary"
              loading={c.testSending}
              onClick={() => void c.handleSendTest()}
            >
              <MailCheck size={14} aria-hidden="true" />
              Gửi email thử nghiệm
            </Button>
          </div>
        </div>
      </Card>
    </div>
  );
}
