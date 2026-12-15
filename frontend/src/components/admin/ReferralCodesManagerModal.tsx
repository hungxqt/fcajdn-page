import { useCallback, useEffect, useId, useState, type FormEvent } from 'react';
import { Check, Copy, Link2, Plus } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Button } from '../ui/Button';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Field, TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import {
  createAdminReferralCode,
  listAdminReferralCodes,
  updateAdminReferralCode,
} from '../../lib/api';
import {
  PARTNER_CATEGORY_OPTIONS,
  buildReferralShareUrl,
  formatPartnerCategoryLabel,
} from '../../lib/attribution';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { ReferralCodeView } from '../../types/api';

const REF_CODE_REGEX = /^[a-z0-9][a-z0-9_-]{1,39}$/;

export interface ReferralCodesManagerPanelProps {
  fixedEventId?: string | null;
  fixedEventTitle?: string;
  isGlobalAdmin: boolean;
  availableEvents?: Array<{ id: string; title: string }>;
  onCodesChanged?: () => void;
}

export function ReferralCodesManagerPanel({
  fixedEventId = null,
  fixedEventTitle,
  isGlobalAdmin,
  availableEvents = [],
  onCodesChanged,
}: ReferralCodesManagerPanelProps) {
  const formHeadingId = useId();
  const builderHeadingId = useId();
  const listCaptionId = useId();
  const shareUrlLabelId = useId();

  const [codes, setCodes] = useState<ReferralCodeView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [togglingId, setTogglingId] = useState<string | null>(null);

  const [codeInput, setCodeInput] = useState('');
  const [labelInput, setLabelInput] = useState('');
  const [categoryInput, setCategoryInput] = useState('ambassador');
  const [formEventId, setFormEventId] = useState(fixedEventId ?? '');
  const [formError, setFormError] = useState<string | null>(null);

  const [builderEventId, setBuilderEventId] = useState(fixedEventId ?? '');
  const [builderRefCode, setBuilderRefCode] = useState('');
  const [builderUtmSource, setBuilderUtmSource] = useState('');
  const [builderUtmMedium, setBuilderUtmMedium] = useState('');
  const [builderUtmCampaign, setBuilderUtmCampaign] = useState('');
  const [builderUtmContent, setBuilderUtmContent] = useState('');
  const [copyFeedback, setCopyFeedback] = useState<{ url: string; success: boolean } | null>(null);

  const loadCodes = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const res = await listAdminReferralCodes({
        event_id: fixedEventId ?? undefined,
        signal,
      });
      setCodes(res.codes ?? []);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      setLoading(false);
    }
  }, [fixedEventId]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadCodes(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadCodes]);

  const origin =
    typeof window !== 'undefined' && window.location.origin ? window.location.origin : 'https://fcajdn.vn';

  const shareUrl = buildReferralShareUrl({
    origin,
    eventId: fixedEventId ?? (builderEventId || null),
    code: builderRefCode || null,
    utmSource: builderUtmSource || null,
    utmMedium: builderUtmMedium || null,
    utmCampaign: builderUtmCampaign || null,
    utmContent: builderUtmContent || null,
  });

  const copyResult = copyFeedback?.url === shareUrl ? copyFeedback.success : null;
  const landingTitle = fixedEventTitle
    ?? availableEvents.find((event) => event.id === builderEventId)?.title
    ?? (fixedEventId ? 'Selected event' : 'Events directory');
  const landingPath = new URL(shareUrl).pathname;
  const scopeTitle = availableEvents.find((event) => event.id === formEventId)?.title
    ?? 'Community-wide (all events)';

  const handleCopyShareLink = async () => {
    try {
      await navigator.clipboard.writeText(shareUrl);
      setCopyFeedback({ url: shareUrl, success: true });
    } catch {
      setCopyFeedback({ url: shareUrl, success: false });
    }
  };

  const handleCreateCode = async (event: FormEvent) => {
    event.preventDefault();
    if (submitting) return;
    const normalizedCode = codeInput.trim().toLowerCase();
    const trimmedLabel = labelInput.trim();
    if (!REF_CODE_REGEX.test(normalizedCode)) {
      setFormError("Code must be 2–40 lowercase characters (letters, digits, '-' or '_'), starting with a letter or digit.");
      return;
    }
    if (trimmedLabel.length < 2 || trimmedLabel.length > 120) {
      setFormError('Label must be between 2 and 120 characters.');
      return;
    }
    setSubmitting(true);
    setFormError(null);
    setError(null);
    try {
      const targetEventId = fixedEventId ?? (isGlobalAdmin ? (formEventId || null) : null);
      const created = await createAdminReferralCode({
        code: normalizedCode,
        label: trimmedLabel,
        partner_category: categoryInput,
        event_id: targetEventId,
      });
      setCodeInput('');
      setLabelInput('');
      setBuilderRefCode(created.code);
      await loadCodes();
      onCodesChanged?.();
    } catch (err) {
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  const handleToggleActive = async (item: ReferralCodeView) => {
    if (togglingId) return;
    setTogglingId(item.id);
    setError(null);
    try {
      await updateAdminReferralCode(item.id, { is_active: !item.is_active });
      await loadCodes();
      onCodesChanged?.();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setTogglingId(null);
    }
  };

  const activeCodes = codes.filter((c) => c.is_active);
  const canEditCode = (item: ReferralCodeView) =>
    isGlobalAdmin || (fixedEventId !== null && item.event_id === fixedEventId);

  return (
    <div className="@container ui-flex min-w-0 ui-flex-col ui-gap-5">
      {error ? <Alert tone="destructive">{error}</Alert> : null}

      <Card compact role="region" aria-labelledby={builderHeadingId} className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex ui-items-center ui-gap-2">
          <Link2 className="size-ext-16 text-text-muted" aria-hidden="true" />
          <h3 id={builderHeadingId} className="ui-m-0 text-sm font-semibold text-text-strong">
            Share link &amp; UTM builder
          </h3>
        </div>
        <div className="grid grid-cols-1 ui-gap-3 @md:grid-cols-2 items-start">
          <div className="min-w-0 @md:col-span-2">
            {!fixedEventId && availableEvents.length > 0 ? (
              <Field id="share-builder-event" label="Landing page">
                <NativeSelect
                  id="share-builder-event"
                  className="w-full"
                  aria-describedby="share-builder-landing-selection"
                  value={builderEventId}
                  onChange={(e) => setBuilderEventId(e.target.value)}
                >
                  <option value="">Events directory (/events)</option>
                  {availableEvents.map((ev) => (
                    <option key={ev.id} value={ev.id}>
                      {ev.title}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
            ) : <p className="ui-m-0 font-medium">Landing page</p>}
            <p id="share-builder-landing-selection" className="ui-m-0 mt-1 wrap-anywhere text-xs text-text-muted">
              {landingTitle} · <span className="font-mono">{landingPath}</span>
            </p>
          </div>
          <Field id="share-builder-code" label="Referral code (?ref=)">
            <NativeSelect
              id="share-builder-code"
              className="w-full"
              value={builderRefCode}
              onChange={(e) => setBuilderRefCode(e.target.value)}
            >
              <option value="">None (UTM only)</option>
              {activeCodes.map((c) => (
                <option key={c.id} value={c.code}>
                  {c.code} — {c.label}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <TextInput
            id="share-builder-utm-source"
            label="utm_source"
            placeholder="e.g. facebook"
            value={builderUtmSource}
            maxLength={64}
            onChange={(e) => setBuilderUtmSource(e.target.value)}
          />
          <TextInput
            id="share-builder-utm-medium"
            label="utm_medium"
            placeholder="e.g. social"
            value={builderUtmMedium}
            maxLength={64}
            onChange={(e) => setBuilderUtmMedium(e.target.value)}
          />
          <TextInput
            id="share-builder-utm-campaign"
            label="utm_campaign"
            placeholder="e.g. meetup_14"
            value={builderUtmCampaign}
            maxLength={80}
            onChange={(e) => setBuilderUtmCampaign(e.target.value)}
          />
          <TextInput
            id="share-builder-utm-content"
            label="utm_content"
            placeholder="e.g. poster_qr"
            value={builderUtmContent}
            maxLength={80}
            onChange={(e) => setBuilderUtmContent(e.target.value)}
          />
        </div>
        <div className="ui-flex min-w-0 ui-flex-col items-start ui-gap-2">
          <p id={shareUrlLabelId} className="ui-m-0 text-sm font-medium">Generated shareable URL</p>
          <div
            role="textbox"
            aria-readonly="true"
            aria-labelledby={shareUrlLabelId}
            tabIndex={0}
            className="w-full select-text wrap-anywhere rounded-md border border-solid border-border-default p-2 font-mono text-xs focus-visible:outline-hidden focus-visible:shadow-focus"
          >
            {shareUrl}
          </div>
          <Button type="button" variant="secondary" onClick={() => void handleCopyShareLink()}>
            {copyResult ? <Check className="size-ext-16" aria-hidden="true" /> : <Copy className="size-ext-16" aria-hidden="true" />}
            Copy share link
          </Button>
          {copyResult === false ? (
            <Alert tone="destructive">Could not copy your share link. Select the URL to copy it manually.</Alert>
          ) : <span role="status">{copyResult ? 'Share link copied' : ''}</span>}
        </div>
      </Card>

      <Card compact role="region" aria-labelledby={formHeadingId} className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <h3 id={formHeadingId} className="ui-m-0 text-sm font-semibold text-text-strong">
            Create referral code
          </h3>
          {fixedEventTitle && <p className="ui-m-0 wrap-anywhere text-sm text-text-muted">Scoped to {fixedEventTitle}</p>}
        </div>
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}
        <form onSubmit={(e) => void handleCreateCode(e)} className="grid grid-cols-1 ui-gap-3 @md:grid-cols-2 items-start" noValidate>
          <TextInput
            id="referral-code-slug"
            label="Referral code"
            placeholder="e.g. dut-aws-club"
            value={codeInput}
            maxLength={40}
            required
            onChange={(e) => setCodeInput(e.target.value)}
          />
          <TextInput
            id="referral-code-label"
            label="Partner or campaign label"
            placeholder="e.g. DUT AWS Cloud Club"
            value={labelInput}
            maxLength={120}
            required
            onChange={(e) => setLabelInput(e.target.value)}
          />
          <Field id="referral-code-category" label="Partner category">
            <NativeSelect
              id="referral-code-category"
              className="w-full"
              value={categoryInput}
              onChange={(e) => setCategoryInput(e.target.value)}
            >
              {PARTNER_CATEGORY_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </NativeSelect>
          </Field>
          {!fixedEventId && isGlobalAdmin ? (
            <div className="min-w-0 wrap-anywhere @md:col-span-2">
              <Field id="referral-code-scope-event" label="Scope" hint={scopeTitle}>
                <NativeSelect
                  id="referral-code-scope-event"
                  className="w-full"
                  aria-describedby="referral-code-scope-event-hint"
                  value={formEventId}
                  onChange={(e) => setFormEventId(e.target.value)}
                >
                  <option value="">Community-wide (all events)</option>
                  {availableEvents.map((ev) => (
                    <option key={ev.id} value={ev.id}>
                      {ev.title}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
            </div>
          ) : null}
          <div className="@md:col-span-2">
            <Button type="submit" size="sm" loading={submitting}>
              <Plus className="size-ext-16" aria-hidden="true" />
              Create referral code
            </Button>
          </div>
        </form>
      </Card>

      {loading ? (
        <LoadingState label="Loading referral codes..." />
      ) : codes.length === 0 ? (
        <EmptyState
          title="No referral codes yet"
          description="Create your first partner or ambassador referral code above to track conversions cleanly."
        />
      ) : (
        <div tabIndex={0} role="region" aria-labelledby={listCaptionId} className="wave5-table-wrapper">
          <table className="wave5-table wave5-table-stacked">
            <caption id={listCaptionId} className="sr-only">
              Configured referral and ambassador codes with conversion counts
            </caption>
            <thead>
              <tr>
                <th scope="col">Code</th>
                <th scope="col">Label</th>
                <th scope="col">Category</th>
                <th scope="col">Scope</th>
                <th scope="col">Status</th>
                <th scope="col">Applied / Confirmed / Checked in</th>
                <th scope="col">Actions</th>
              </tr>
            </thead>
            <tbody>
              {codes.map((item) => {
                const editable = canEditCode(item);
                return (
                  <tr key={item.id}>
                    <th scope="row" className="font-mono text-xs">{item.code}</th>
                    <td data-label="Label" className="wrap-anywhere">{item.label}</td>
                    <td data-label="Category">{formatPartnerCategoryLabel(item.partner_category)}</td>
                    <td data-label="Scope">
                      {item.event_id ? (item.event_title ?? 'Event-scoped') : 'Community-wide'}
                    </td>
                    <td data-label="Status">
                      <Badge tone={item.is_active ? 'ink' : 'neutral'}>
                        {item.is_active ? 'Active' : 'Inactive'}
                      </Badge>
                    </td>
                    <td data-label="Applied / Confirmed / Checked in" className="tabular-nums">
                      {item.applied_count} / {item.confirmed_count} / {item.checked_in_count}
                    </td>
                    <td data-label="Actions">
                      <div className="ui-flex ui-flex-wrap ui-gap-2">
                        {item.is_active ? (
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            onClick={() => setBuilderRefCode(item.code)}
                          >
                            Use in builder
                          </Button>
                        ) : null}
                        {editable ? (
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            loading={togglingId === item.id}
                            onClick={() => void handleToggleActive(item)}
                          >
                            {item.is_active ? 'Deactivate' : 'Activate'}
                          </Button>
                        ) : (
                          <span className="text-xs text-text-subtle">Global read-only</span>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

export interface ReferralCodesManagerModalProps {
  open: boolean;
  onClose: () => void;
  availableEvents?: Array<{ id: string; title: string }>;
  onCodesChanged?: () => void;
}

export function ReferralCodesManagerModal({
  open,
  onClose,
  availableEvents = [],
  onCodesChanged,
}: ReferralCodesManagerModalProps) {
  if (!open) return null;

  return (
    <Modal
      open={open}
      size="lg"
      title="Referral codes & share link builder"
      onClose={onClose}
      footer={
        <Button type="button" variant="secondary" onClick={onClose}>
          Close
        </Button>
      }
    >
      <ReferralCodesManagerPanel
        isGlobalAdmin={true}
        availableEvents={availableEvents}
        onCodesChanged={onCodesChanged}
      />
    </Modal>
  );
}
