import { useEffect, useMemo, type RefObject } from 'react';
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

function decodeBase64PngBlob(base64Png: string): Blob {
  const binary = window.atob(base64Png);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: 'image/png' });
}

export function PreviewEmailPanel({
  controller: c,
  testEmailRef,
}: {
  controller: ManualEmailModalController;
  testEmailRef: RefObject<HTMLInputElement | null>;
}) {
  const previewQrBase64 = c.previewResult?.preview_qr_png_base64 ?? null;
  const previewQrBlobUrl = useMemo(() => {
    if (!previewQrBase64 || typeof URL.createObjectURL !== 'function') {
      return null;
    }
    return URL.createObjectURL(decodeBase64PngBlob(previewQrBase64));
  }, [previewQrBase64]);

  useEffect(() => {
    if (!previewQrBlobUrl || typeof URL.revokeObjectURL !== 'function') {
      return undefined;
    }
    return () => {
      URL.revokeObjectURL(previewQrBlobUrl);
    };
  }, [previewQrBlobUrl]);

  return (
    <div role="tabpanel" className="flex flex-col gap-4">
      <Alert tone="info" title="Safe preview &amp; test send mode">
        Does not create real queue records or expose real internal links or verification codes. Test emails
        are always prefixed with <strong>[TEST]</strong>.
      </Alert>

      <div className="filter-grid-compact">
        <SelectField
          id={`${c.baseId}-preview-type`}
          label="Email template to test"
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
          label="Simulated recipient name"
          placeholder="Nguyễn Văn An"
          value={c.previewRecipientName}
          onChange={(e) => c.setPreviewRecipientName(e.target.value)}
        />
      </div>

      {c.previewSpec.requiresEvent ? (
        <SearchableEntityPicker
          id={`${c.baseId}-preview-event`}
          label="Event context (optional)"
          searchPlaceholder="Choose a real event to build sample data..."
          emptyHint="No matching events."
          selected={c.previewEvent}
          onSelect={c.setPreviewEvent}
          fetchItems={c.fetchEvents}
          renderTitle={(ev) => ev.title}
          renderSubtitle={(ev) =>
            ev.status ? `ID: ${ev.id} • Status: ${ev.status}` : `ID: ${ev.id}`
          }
        />
      ) : null}

      {c.previewSpec.hasDecisionVariant ||
        c.previewSpec.hasAfterApprovalVariant ||
        c.previewSpec.hasLocationVariant ||
        c.previewSpec.hasTopicVariant ? (
        <Card compact>
          <div className="flex flex-col gap-3">
            <span className="field-label m-0">Template display variants</span>
            <div className="filter-grid-compact">
              {c.previewSpec.hasDecisionVariant ? (
                <SelectField
                  id={`${c.baseId}-var-decision`}
                  label="Review decision"
                  value={c.variantDecision}
                  onChange={(e) =>
                    c.setVariantDecision(e.target.value as 'approved' | 'rejected')
                  }
                >
                  <option value="approved">Approved (approved)</option>
                  <option value="rejected">Rejected (rejected)</option>
                </SelectField>
              ) : null}

              {c.previewSpec.hasAfterApprovalVariant ? (
                <label className="ui-flex ui-items-center ui-gap-2 text-sm text-text-default self-end pb-2">
                  <input
                    type="checkbox"
                    checked={c.variantAfterApproval}
                    onChange={(e) => c.setVariantAfterApproval(e.target.checked)}
                  />
                  <span>After prior approval</span>
                </label>
              ) : null}

              {c.previewSpec.hasLocationVariant ? (
                <SelectField
                  id={`${c.baseId}-var-location`}
                  label="Format"
                  value={c.variantLocationType}
                  onChange={(e) => c.setVariantLocationType(e.target.value as LocationType)}
                >
                  <option value="in_person">In person (in_person)</option>
                  <option value="online">Online (online)</option>
                  <option value="hybrid">Hybrid (hybrid)</option>
                </SelectField>
              ) : null}

              {c.previewSpec.hasTopicVariant ? (
                <TextInput
                  id={`${c.baseId}-var-topic`}
                  label="Sample topic title"
                  value={c.variantTopicTitle}
                  onChange={(e) => c.setVariantTopicTitle(e.target.value)}
                />
              ) : null}
            </div>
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
          Preview template
        </Button>
        {c.previewResult ? <Badge tone="neutral">{c.previewResult.family}</Badge> : null}
      </div>

      {c.previewError ? (
        <Alert tone="destructive" title="Could not build the preview">
          {c.previewError}
        </Alert>
      ) : null}

      {c.previewResult ? (
        <div className="flex flex-col gap-3">
          <div>
            <div className="field-label mb-1">Email subject</div>
            <pre className="code-preview-block">
              <code>{c.previewResult.subject}</code>
            </pre>
          </div>

          <div className="tabs" role="tablist" aria-label="Preview content format">
            <button
              type="button"
              role="tab"
              aria-selected={c.previewTab === 'text'}
              className={`tab-btn ${c.previewTab === 'text' ? 'active' : ''}`}
              onClick={() => c.setPreviewTab('text')}
            >
              Plain text content (text.t)
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={c.previewTab === 'html'}
              className={`tab-btn ${c.previewTab === 'html' ? 'active' : ''}`}
              onClick={() => c.setPreviewTab('html')}
            >
              HTML source (html.t)
            </button>
          </div>

          <div role="tabpanel">
            <pre className="code-preview-block">
              <code>{c.previewTab === 'text' ? c.previewResult.text : c.previewResult.html}</code>
            </pre>
          </div>

          {c.previewResult.preview_qr_ticket_id ? (
            <Card compact>
              <div className="flex flex-wrap items-center gap-4">
                {previewQrBlobUrl ? (
                  <img
                    src={previewQrBlobUrl}
                    alt="Demonstration check-in QR preview"
                    className="theme-paper h-28 w-28 border border-border bg-surface-base p-1"
                  />
                ) : null}
                <div className="flex flex-col gap-1 text-xs text-muted-foreground">
                  <span className="font-semibold text-foreground">
                    Demo QR preview (invalid for real check-in)
                  </span>
                  <span>
                    Ticket ID: <code>{c.previewResult.preview_qr_ticket_id}</code>
                  </span>
                  {c.previewResult.preview_qr_payload ? (
                    <span>
                      QR payload: <code>{c.previewResult.preview_qr_payload}</code>
                    </span>
                  ) : null}
                </div>
              </div>
            </Card>
          ) : null}
        </div>
      ) : null}

      <Card compact>
        <div className="flex flex-col gap-3">
          {c.testSendSuccess ? (
            <Alert tone="success" title="Test email sent">
              {c.testSendSuccess}
            </Alert>
          ) : null}
          {c.testSendError ? (
            <Alert tone="destructive" title="Could not send the test email">
              {c.testSendError}
            </Alert>
          ) : null}

          <div className="flex flex-wrap items-end gap-3">
            <div className="flex-1">
              <Field
                id={`${c.baseId}-test-to-email`}
                label="Email to receive the test [TEST]"
                hint="Leave blank to send to the current admin email. In production only active admin addresses are allowed."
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
              Send test email
            </Button>
          </div>
        </div>
      </Card>
    </div>
  );
}
