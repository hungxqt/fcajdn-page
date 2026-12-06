import { useEffect, useId, useRef, useState } from 'react';
import { Calendar, Copy, ExternalLink } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { SelectField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import {
  applyFeedAlarmParam,
  buildGoogleCalendarSubscribeUrl,
  buildOutlookWebSubscribeUrl,
  CALENDAR_REMINDER_OPTIONS,
  parseReminderMinutes,
  toAbsoluteCalendarUrl,
  toWebcalUrl,
  type CalendarReminderMinutes,
} from '../../lib/calendarSubscribe';

export interface CalendarSubscribeDialogProps {
  open: boolean;
  onClose: () => void;
  title?: string;
  description?: string;
  calendarName?: string;
  feedUrl: string;
  isPrivateFeed?: boolean;
  allowAlarmQuery?: boolean;
}

export function CalendarSubscribeDialog({
  open,
  onClose,
  title = 'Subscribe to calendar',
  description = 'Choose your calendar app or copy the .ics feed link. Updates sync automatically.',
  calendarName = 'FCAJ Da Nang Events',
  feedUrl,
  isPrivateFeed = false,
  allowAlarmQuery = false,
}: CalendarSubscribeDialogProps) {
  const alarmId = useId();
  const urlInputId = useId();
  const [alarm, setAlarm] = useState<CalendarReminderMinutes>(null);
  const [copyMessage, setCopyMessage] = useState('');
  const copyTimerRef = useRef<number | null>(null);
  const copyRepeatRef = useRef(0);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const handleClose = () => {
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    setCopyMessage('');
    onClose();
  };

  const absoluteBaseUrl = toAbsoluteCalendarUrl(feedUrl);
  const effectiveUrl = allowAlarmQuery ? applyFeedAlarmParam(absoluteBaseUrl, alarm) : absoluteBaseUrl;
  const webcalUrl = toWebcalUrl(effectiveUrl);
  const googleUrl = buildGoogleCalendarSubscribeUrl(effectiveUrl);
  const outlookUrl = buildOutlookWebSubscribeUrl(effectiveUrl, calendarName);

  const handleCopy = async () => {
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    try {
      await navigator.clipboard.writeText(effectiveUrl);
      copyRepeatRef.current += 1;
      const suffix = copyRepeatRef.current % 2 === 1 ? '\u00A0' : '';
      setCopyMessage(`Copied feed URL.${suffix}`);
      copyTimerRef.current = window.setTimeout(() => {
        setCopyMessage('');
        copyTimerRef.current = null;
      }, 2500);
    } catch {
      setCopyMessage('Copy failed. Select and copy the URL above manually.');
    }
  };

  return (
    <Modal open={open} onClose={handleClose} title={title} size="md">
      <div className="ui-flex ui-flex-col ui-gap-4">
        <p className="ui-m-0 text-sm text-text-muted">{description}</p>

        {isPrivateFeed ? (
          <Alert tone="warning" title="Private feed URL">
            Keep this link secret. Anyone with this URL can read your personal event calendar and online meeting links.
          </Alert>
        ) : null}

        {allowAlarmQuery ? (
          <SelectField
            id={alarmId}
            label="Event reminder alert"
            hint="Adds a default calendar notification on confirmed events when supported by your app."
            value={alarm === null ? '' : String(alarm)}
            onChange={(e) => setAlarm(parseReminderMinutes(e.target.value))}
          >
            {CALENDAR_REMINDER_OPTIONS.map((opt) => (
              <option key={opt.value || 'none'} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </SelectField>
        ) : null}

        <div className="grid ui-gap-2 sm:grid-cols-3">
          <Button asChild variant="outline">
            <a href={webcalUrl}>
              <Calendar className="size-ext-16" aria-hidden="true" />
              Apple Calendar
            </a>
          </Button>
          <Button asChild variant="outline">
            <a href={googleUrl} target="_blank" rel="noopener noreferrer">
              <ExternalLink className="size-ext-16" aria-hidden="true" />
              Google Calendar
            </a>
          </Button>
          <Button asChild variant="outline">
            <a href={outlookUrl} target="_blank" rel="noopener noreferrer">
              <ExternalLink className="size-ext-16" aria-hidden="true" />
              Outlook Web
            </a>
          </Button>
        </div>

        <div className="ui-flex ui-flex-col ui-gap-2">
          <label htmlFor={urlInputId} className="text-xs font-medium text-text-strong">
            Subscription URL (.ics)
          </label>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <input
              id={urlInputId}
              type="text"
              readOnly
              value={effectiveUrl}
              className="min-w-0 flex-1 rounded-sm border border-solid border-border-hairline bg-surface-muted px-3 py-2 font-mono text-xs text-text-strong"
            />
            <Button type="button" variant="secondary" size="sm" onClick={() => void handleCopy()}>
              <Copy className="size-ext-16" aria-hidden="true" />
              Copy URL
            </Button>
          </div>
          <p role="status" aria-live="polite" className="ui-m-0 min-h-4 text-xs text-text-muted">
            {copyMessage}
          </p>
        </div>
      </div>
    </Modal>
  );
}
