import { useState, type FormEvent } from 'react';
import {
  CHATOPS_PROVIDERS,
  CHATOPS_SUBSCRIBABLE_TRIGGERS,
  createChatopsEndpoint,
  parseCapacityPcts,
  updateChatopsEndpoint,
  validateWebhookUrlClient,
} from '../../../lib/chatopsApi';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import type {
  AdminEventSummaryView,
  ChatopsEndpointView,
  ChatopsProvider,
  ChatopsThresholdConfig,
  ChatopsTriggerType,
} from '../../../types/api';
import { Alert } from '../../ui/Alert';
import { Button } from '../../ui/Button';
import { Checkbox } from '../../ui/Checkbox';
import { SelectField, TextInput } from '../../ui/FormFields';
import { Modal } from '../../ui/Modal';
import { PasswordField } from '../../ui/PasswordField';

export interface ChatopsEndpointModalProps {
  open: boolean;
  initialEndpoint: ChatopsEndpointView | null;
  events: ReadonlyArray<AdminEventSummaryView>;
  defaultEventId?: string | null;
  /** When true, pre-checks enable flag on an auto-disabled endpoint so admin can rotate secret & re-enable in one step. */
  reEnableMode?: boolean;
  onClose: () => void;
  onSaved: (endpoint: ChatopsEndpointView, isEdit: boolean) => void;
}

const DEFAULT_TRIGGERS: ChatopsTriggerType[] = [
  'speaker_submission_received',
  'event_capacity_threshold',
];

function parseOptionalPositiveInt(
  raw: string,
  fieldLabel: string,
  maxValue: number,
): { value: number | null; error?: string } {
  const trimmed = raw.trim();
  if (!trimmed) return { value: null };
  if (!/^\d+$/.test(trimmed)) {
    return { value: null, error: `${fieldLabel} must be a whole number.` };
  }
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed) || parsed < 1 || parsed > maxValue) {
    return { value: null, error: `${fieldLabel} must be between 1 and ${maxValue}.` };
  }
  return { value: parsed };
}

function parseTelegramInt(
  raw: string,
  required: boolean,
  allowNegative: boolean,
  fieldLabel: string,
): { value: number | null; error?: string } {
  const trimmed = raw.trim();
  if (!trimmed) {
    return required ? { value: null, error: `${fieldLabel} is required.` } : { value: null };
  }
  const pattern = allowNegative ? /^-?\d+$/ : /^\d+$/;
  if (!pattern.test(trimmed)) {
    return {
      value: null,
      error: allowNegative
        ? `${fieldLabel} must be a numeric Telegram chat ID (e.g. -1001234567890).`
        : `${fieldLabel} must be a positive integer.`,
    };
  }
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed) || parsed === 0 || (!allowNegative && parsed < 1)) {
    return {
      value: null,
      error: allowNegative
        ? `${fieldLabel} must be a valid non-zero integer.`
        : `${fieldLabel} must be a positive integer.`,
    };
  }
  return { value: parsed };
}

function ChatopsEndpointForm({
  formId,
  initialEndpoint,
  events,
  defaultEventId,
  reEnableMode,
  submitting,
  setSubmitting,
  onSaved,
}: {
  formId: string;
  initialEndpoint: ChatopsEndpointView | null;
  events: ReadonlyArray<AdminEventSummaryView>;
  defaultEventId: string | null;
  reEnableMode: boolean;
  submitting: boolean;
  setSubmitting: (busy: boolean) => void;
  onSaved: (endpoint: ChatopsEndpointView, isEdit: boolean) => void;
}) {
  const isEdit = initialEndpoint !== null;
  const tc = initialEndpoint?.threshold_config;

  const [name, setName] = useState(initialEndpoint?.name ?? '');
  const [provider, setProvider] = useState<ChatopsProvider>(
    initialEndpoint?.provider ?? 'discord',
  );
  const [eventId, setEventId] = useState(initialEndpoint?.event_id ?? defaultEventId ?? '');
  // Write-only credential inputs ALWAYS start empty and never prefill existing secrets.
  const [webhookUrl, setWebhookUrl] = useState('');
  const [telegramBotToken, setTelegramBotToken] = useState('');
  const [telegramChatId, setTelegramChatId] = useState(
    initialEndpoint?.telegram_chat_id != null ? String(initialEndpoint.telegram_chat_id) : '',
  );
  const [telegramThreadId, setTelegramThreadId] = useState(
    initialEndpoint?.telegram_thread_id != null
      ? String(initialEndpoint.telegram_thread_id)
      : '',
  );
  const [enabledTriggers, setEnabledTriggers] = useState<ChatopsTriggerType[]>(
    initialEndpoint?.enabled_triggers ?? DEFAULT_TRIGGERS,
  );
  const [isEnabled, setIsEnabled] = useState(
    initialEndpoint ? (reEnableMode ? true : initialEndpoint.is_enabled) : true,
  );

  const [pendingReg, setPendingReg] = useState(
    tc?.pending_reg != null ? String(tc.pending_reg) : '',
  );
  const [pendingCfp, setPendingCfp] = useState(
    tc?.pending_cfp != null ? String(tc.pending_cfp) : '',
  );
  const [staleHours, setStaleHours] = useState(
    tc?.stale_hours != null ? String(tc.stale_hours) : '',
  );
  const [capacityPcts, setCapacityPcts] = useState(
    tc?.capacity_pcts != null ? tc.capacity_pcts.join(', ') : '',
  );
  const [emailFailed1h, setEmailFailed1h] = useState(
    tc?.email_failed_1h != null ? String(tc.email_failed_1h) : '',
  );
  const [seatRelease1h, setSeatRelease1h] = useState(
    tc?.seat_release_1h != null ? String(tc.seat_release_1h) : '',
  );

  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const effectiveEventScope = isEdit ? (initialEndpoint?.event_id ?? '') : eventId;
  const isEventScoped = Boolean(effectiveEventScope);
  const providerMeta =
    CHATOPS_PROVIDERS.find((item) => item.value === provider) ?? CHATOPS_PROVIDERS[0];

  const handleEventScopeChange = (nextEventId: string) => {
    setEventId(nextEventId);
    if (nextEventId) {
      setEnabledTriggers((prev) => prev.filter((item) => item !== 'email_delivery_spike'));
    }
  };

  const toggleTrigger = (trigger: ChatopsTriggerType, checked: boolean) => {
    setEnabledTriggers((prev) => {
      if (checked) {
        return prev.includes(trigger) ? prev : [...prev, trigger];
      }
      return prev.filter((item) => item !== trigger);
    });
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (submitting) return;
    setErrorMsg(null);
    const nextFieldErrors: Record<string, string> = {};

    const trimmedName = name.trim();
    if (!trimmedName || trimmedName.length > 100) {
      nextFieldErrors.name = 'Enter an endpoint name between 1 and 100 characters.';
    }

    const filteredTriggers = enabledTriggers.filter(
      (item) => !(isEventScoped && item === 'email_delivery_spike'),
    );
    if (filteredTriggers.length === 0) {
      nextFieldErrors.triggers = 'Select at least one alert trigger.';
    }

    const trimmedWebhook = webhookUrl.trim();
    const trimmedBotToken = telegramBotToken.trim();

    if (provider === 'telegram') {
      if (!isEdit && !trimmedBotToken) {
        nextFieldErrors.telegramBotToken = 'Enter a Telegram Bot API token.';
      }
      const chatParsed = parseTelegramInt(telegramChatId, true, true, 'Telegram chat ID');
      if (chatParsed.error) nextFieldErrors.telegramChatId = chatParsed.error;

      const threadParsed = parseTelegramInt(telegramThreadId, false, false, 'Topic / thread ID');
      if (threadParsed.error) nextFieldErrors.telegramThreadId = threadParsed.error;
    } else {
      if (!isEdit && !trimmedWebhook) {
        nextFieldErrors.webhookUrl = 'Enter an HTTPS webhook URL.';
      } else if (trimmedWebhook) {
        const urlValidationErr = validateWebhookUrlClient(provider, trimmedWebhook);
        if (urlValidationErr) {
          nextFieldErrors.webhookUrl = urlValidationErr;
        }
      }
    }

    const regRes = parseOptionalPositiveInt(pendingReg, 'Pending registrations threshold', 10_000);
    if (regRes.error) nextFieldErrors.pendingReg = regRes.error;
    const cfpRes = parseOptionalPositiveInt(pendingCfp, 'Pending CFP threshold', 1_000);
    if (cfpRes.error) nextFieldErrors.pendingCfp = cfpRes.error;
    const staleRes = parseOptionalPositiveInt(staleHours, 'Stale hours threshold', 720);
    if (staleRes.error) nextFieldErrors.staleHours = staleRes.error;
    const emailSpikeRes = parseOptionalPositiveInt(
      emailFailed1h,
      'Email failure spike threshold',
      10_000,
    );
    if (emailSpikeRes.error) nextFieldErrors.emailFailed1h = emailSpikeRes.error;
    const seatReleaseRes = parseOptionalPositiveInt(
      seatRelease1h,
      'Seat release spike threshold',
      1_000,
    );
    if (seatReleaseRes.error) nextFieldErrors.seatRelease1h = seatReleaseRes.error;

    let parsedCapacityPcts: number[] | null = null;
    if (capacityPcts.trim()) {
      const capRes = parseCapacityPcts(capacityPcts);
      if (!capRes || capRes.length === 0) {
        nextFieldErrors.capacityPcts =
          'Enter 1 to 5 comma-separated whole percentages between 10 and 100 (for example: 75, 90, 100).';
      } else {
        parsedCapacityPcts = capRes;
      }
    }

    if (Object.keys(nextFieldErrors).length > 0) {
      setFieldErrors(nextFieldErrors);
      setErrorMsg('Review the highlighted fields before saving.');
      return;
    }
    setFieldErrors({});

    const thresholdConfig: ChatopsThresholdConfig = {
      pending_reg: regRes.value,
      pending_cfp: cfpRes.value,
      stale_hours: staleRes.value,
      capacity_pcts: parsedCapacityPcts,
      email_failed_1h: isEventScoped ? null : emailSpikeRes.value,
      seat_release_1h: seatReleaseRes.value,
    };

    const parsedChat =
      provider === 'telegram'
        ? parseTelegramInt(telegramChatId, true, true, 'Telegram chat ID').value
        : null;
    const parsedThread =
      provider === 'telegram'
        ? parseTelegramInt(telegramThreadId, false, false, 'Topic / thread ID').value
        : null;

    setSubmitting(true);
    try {
      let saved: ChatopsEndpointView;
      if (isEdit && initialEndpoint) {
        saved = await updateChatopsEndpoint(initialEndpoint.id, {
          name: trimmedName,
          webhook_url: provider !== 'telegram' && trimmedWebhook ? trimmedWebhook : undefined,
          telegram_bot_token:
            provider === 'telegram' && trimmedBotToken ? trimmedBotToken : undefined,
          telegram_chat_id: provider === 'telegram' ? parsedChat : undefined,
          telegram_thread_id: provider === 'telegram' ? parsedThread : undefined,
          enabled_triggers: filteredTriggers,
          threshold_config: thresholdConfig,
          is_enabled: isEnabled,
        });
      } else {
        saved = await createChatopsEndpoint({
          name: trimmedName,
          provider,
          event_id: eventId || null,
          webhook_url: provider !== 'telegram' ? trimmedWebhook : null,
          telegram_bot_token: provider === 'telegram' ? trimmedBotToken : null,
          telegram_chat_id: provider === 'telegram' ? parsedChat : null,
          telegram_thread_id: provider === 'telegram' ? parsedThread : null,
          enabled_triggers: filteredTriggers,
          threshold_config: thresholdConfig,
          is_enabled: isEnabled,
        });
      }
      onSaved(saved, isEdit);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form id={formId} className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      {isEdit && initialEndpoint?.auto_disabled_reason ? (
        <Alert tone="warning" title="Endpoint auto-disabled by circuit breaker">
          {initialEndpoint.auto_disabled_reason} Rotate the credential if it was revoked upstream,
          confirm &ldquo;Endpoint enabled&rdquo; below, and save to re-enable delivery.
        </Alert>
      ) : null}

      <TextInput
        id="chatops-endpoint-name"
        label="Endpoint name"
        required
        maxLength={100}
        placeholder="e.g. Core Organizers #ops-alerts"
        value={name}
        onChange={(e) => setName(e.target.value)}
        error={fieldErrors.name}
      />

      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        {isEdit ? (
          <div className="ui-flex ui-flex-col gap-1">
            <span className="text-xs font-medium uppercase tracking-wide text-text-muted">
              Provider
            </span>
            <span className="text-sm font-medium text-text-strong">{providerMeta.label}</span>
          </div>
        ) : (
          <SelectField
            id="chatops-provider"
            label="Provider"
            value={provider}
            onChange={(e) => {
              setProvider(e.target.value as ChatopsProvider);
              setFieldErrors((prev) => ({
                ...prev,
                webhookUrl: '',
                telegramBotToken: '',
                telegramChatId: '',
              }));
            }}
            hint={providerMeta.destinationHint}
          >
            {CHATOPS_PROVIDERS.map((item) => (
              <option key={item.value} value={item.value}>
                {item.label}
              </option>
            ))}
          </SelectField>
        )}

        {isEdit ? (
          <div className="ui-flex ui-flex-col gap-1">
            <span className="text-xs font-medium uppercase tracking-wide text-text-muted">
              Event scope
            </span>
            <span className="text-sm font-medium text-text-strong">
              {initialEndpoint?.event_title ?? 'Global (all events)'}
            </span>
          </div>
        ) : (
          <SelectField
            id="chatops-event-scope"
            label="Event scope"
            value={eventId}
            onChange={(e) => handleEventScopeChange(e.target.value)}
            hint="Global endpoints receive cross-event alerts including email failure spikes."
          >
            <option value="">Global (all events)</option>
            {events.map((ev) => (
              <option key={ev.id} value={ev.id}>
                {ev.title}
              </option>
            ))}
          </SelectField>
        )}
      </div>

      {provider === 'telegram' ? (
        <div className="ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <PasswordField
            id="chatops-telegram-token"
            label={isEdit ? 'Rotate Telegram bot token (optional)' : 'Telegram bot token'}
            required={!isEdit}
            autoComplete="new-password"
            placeholder={
              isEdit
                ? 'Leave blank to keep existing encrypted bot token'
                : '123456789:ABCdef...'
            }
            hint={
              isEdit && initialEndpoint
                ? `Stored encrypted at rest (${initialEndpoint.secret_hint}). Only HTTPS requests to api.telegram.org are permitted.`
                : 'Encrypted at rest with AES-256-GCM; never displayed again after saving.'
            }
            value={telegramBotToken}
            onChange={(e) => setTelegramBotToken(e.target.value)}
            error={fieldErrors.telegramBotToken}
          />
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            <TextInput
              id="chatops-telegram-chat-id"
              label="Telegram chat ID"
              required
              inputMode="text"
              placeholder="-1001234567890"
              hint="Group, supergroup, or channel numeric chat ID."
              value={telegramChatId}
              onChange={(e) => setTelegramChatId(e.target.value)}
              error={fieldErrors.telegramChatId}
            />
            <TextInput
              id="chatops-telegram-thread-id"
              label="Forum topic / thread ID (optional)"
              inputMode="numeric"
              placeholder="42"
              hint="Optional message_thread_id for Telegram forum topics."
              value={telegramThreadId}
              onChange={(e) => setTelegramThreadId(e.target.value)}
              error={fieldErrors.telegramThreadId}
            />
          </div>
        </div>
      ) : (
        <PasswordField
          id="chatops-webhook-url"
          label={isEdit ? 'Rotate webhook URL (optional)' : `${providerMeta.label} webhook URL`}
          required={!isEdit}
          autoComplete="new-password"
          placeholder={
            isEdit ? 'Leave blank to keep existing encrypted URL' : providerMeta.destinationHint
          }
          hint={
            isEdit && initialEndpoint
              ? `Stored encrypted at rest (${initialEndpoint.secret_hint}). Leave blank to keep existing credential.`
              : `Encrypted at rest with AES-256-GCM. Only HTTPS URLs matching ${providerMeta.destinationHint} are allowed.`
          }
          value={webhookUrl}
          onChange={(e) => setWebhookUrl(e.target.value)}
          error={fieldErrors.webhookUrl}
        />
      )}

      <fieldset className="ui-m-0 ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline p-4">
        <legend className="px-1 text-sm font-semibold text-text-strong">
          Alert triggers <span aria-hidden="true">*</span>
        </legend>
        <p className="ui-m-0 text-xs text-text-muted">
          All webhook payloads omit attendee and speaker names, emails, and message bodies.
        </p>
        {fieldErrors.triggers ? (
          <span className="text-xs font-medium text-status-error-text" role="alert">
            {fieldErrors.triggers}
          </span>
        ) : null}
        <div className="ui-flex ui-flex-col ui-gap-3">
          {CHATOPS_SUBSCRIBABLE_TRIGGERS.map((trigger) => {
            const disabledForScope = Boolean(trigger.globalOnly && isEventScoped);
            const checked = !disabledForScope && enabledTriggers.includes(trigger.value);
            const inputId = `chatops-trigger-${trigger.value}`;
            return (
              <label
                key={trigger.value}
                htmlFor={inputId}
                className="ui-flex cursor-pointer ui-items-start ui-gap-3 rounded-sm p-1"
              >
                <Checkbox
                  id={inputId}
                  checked={checked}
                  disabled={disabledForScope}
                  onCheckedChange={(state) => toggleTrigger(trigger.value, state === true)}
                />
                <span className="ui-flex ui-flex-col gap-0.5">
                  <span className="text-sm font-medium text-text-strong">{trigger.label}</span>
                  <span className="text-xs text-text-muted">
                    {disabledForScope
                      ? 'Available only on global (all events) endpoints.'
                      : trigger.description}
                  </span>
                </span>
              </label>
            );
          })}
        </div>
      </fieldset>

      <label
        htmlFor="chatops-endpoint-enabled"
        className="ui-flex cursor-pointer ui-items-center ui-gap-3 rounded-md border border-solid border-border-hairline px-4 py-3"
      >
        <Checkbox
          id="chatops-endpoint-enabled"
          checked={isEnabled}
          onCheckedChange={(state) => setIsEnabled(state === true)}
        />
        <span className="ui-flex ui-flex-col">
          <span className="text-sm font-medium text-text-strong">Endpoint enabled</span>
          <span className="text-xs text-text-muted">
            Disabled endpoints pause automatic delivery but keep history and secret intact.
          </span>
        </span>
      </label>

      <details className="rounded-md border border-solid border-border-hairline bg-surface-muted px-4 py-3">
        <summary className="ui-flex min-h-8 cursor-pointer ui-items-center text-sm font-semibold text-text-strong outline-hidden focus-visible:shadow-focus">
          Threshold overrides (optional)
        </summary>
        <p className="ui-m-0 mt-2 text-xs text-text-muted">
          Leave any field blank to use server defaults (10 pending registrations, 5 pending CFPs, 48
          stale hours, 75/90/100% capacity milestones, 5 hourly email failures or seat releases).
        </p>
        <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
          <TextInput
            id="chatops-threshold-pending-reg"
            label="Pending registrations count"
            inputMode="numeric"
            placeholder="10"
            value={pendingReg}
            onChange={(e) => setPendingReg(e.target.value)}
            error={fieldErrors.pendingReg}
          />
          <TextInput
            id="chatops-threshold-pending-cfp"
            label="Pending speaker proposals count"
            inputMode="numeric"
            placeholder="5"
            value={pendingCfp}
            onChange={(e) => setPendingCfp(e.target.value)}
            error={fieldErrors.pendingCfp}
          />
          <TextInput
            id="chatops-threshold-stale-hours"
            label="Stalled application hours"
            inputMode="numeric"
            placeholder="48"
            value={staleHours}
            onChange={(e) => setStaleHours(e.target.value)}
            error={fieldErrors.staleHours}
          />
          <TextInput
            id="chatops-threshold-capacity-pcts"
            label="Capacity milestone percentages"
            placeholder="75, 90, 100"
            hint="Up to 5 comma-separated integers between 10 and 100."
            value={capacityPcts}
            onChange={(e) => setCapacityPcts(e.target.value)}
            error={fieldErrors.capacityPcts}
          />
          <TextInput
            id="chatops-threshold-seat-release"
            label="Hourly seat release threshold"
            inputMode="numeric"
            placeholder="5"
            value={seatRelease1h}
            onChange={(e) => setSeatRelease1h(e.target.value)}
            error={fieldErrors.seatRelease1h}
          />
          {!isEventScoped ? (
            <TextInput
              id="chatops-threshold-email-failed"
              label="Hourly email failure spike"
              inputMode="numeric"
              placeholder="5"
              value={emailFailed1h}
              onChange={(e) => setEmailFailed1h(e.target.value)}
              error={fieldErrors.emailFailed1h}
            />
          ) : null}
        </div>
      </details>
    </form>
  );
}

export function ChatopsEndpointModal({
  open,
  initialEndpoint,
  events,
  defaultEventId = null,
  reEnableMode = false,
  onClose,
  onSaved,
}: ChatopsEndpointModalProps) {
  const [submitting, setSubmitting] = useState(false);
  const isEdit = initialEndpoint !== null;
  const title = isEdit
    ? reEnableMode
      ? `Re-enable & rotate secret: ${initialEndpoint.name}`
      : `Edit endpoint: ${initialEndpoint.name}`
    : 'Add ChatOps webhook endpoint';

  const formId = 'chatops-endpoint-form';
  const formKey = `${initialEndpoint?.id ?? 'new'}:${defaultEventId ?? ''}:${reEnableMode ? 'reenable' : 'edit'}`;

  return (
    <Modal
      open={open}
      size="lg"
      title={title}
      onClose={() => {
        if (!submitting) onClose();
      }}
      footer={
        <>
          <Button type="button" variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form={formId} loading={submitting}>
            {isEdit ? (reEnableMode ? 'Save & re-enable' : 'Save changes') : 'Create endpoint'}
          </Button>
        </>
      }
    >
      {open ? (
        <ChatopsEndpointForm
          key={formKey}
          formId={formId}
          initialEndpoint={initialEndpoint}
          events={events}
          defaultEventId={defaultEventId}
          reEnableMode={reEnableMode}
          submitting={submitting}
          setSubmitting={setSubmitting}
          onSaved={onSaved}
        />
      ) : null}
    </Modal>
  );
}
