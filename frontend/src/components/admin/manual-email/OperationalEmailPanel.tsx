import { Alert } from '../../ui/Alert';
import { SelectField, TextInput } from '../../ui/FormFields';
import type { RefObject } from 'react';
import type { ManualEmailType } from '../../../types/api';
import { EmailTypeOptgroups } from './EmailTypeOptgroups';
import { SearchableEntityPicker } from './SearchableEntityPicker';
import type { ManualEmailModalController } from './useManualEmailModal';

interface OperationalEmailPanelProps {
  controller: ManualEmailModalController;
  userPickerInputRef: RefObject<HTMLInputElement | null>;
  eventPickerInputRef: RefObject<HTMLInputElement | null>;
}

export function OperationalEmailPanel({
  controller: c,
  userPickerInputRef,
  eventPickerInputRef,
}: OperationalEmailPanelProps) {
  return (
    <div role="tabpanel">
      <form
        id={`${c.baseId}-op-form`}
        className="flex flex-col gap-4"
        onSubmit={(e) => void c.handleOperationalSubmit(e)}
        noValidate
      >
        {c.dispatchSuccess ? (
          <Alert tone="success" title="Email queued">
            {c.dispatchSuccess}
          </Alert>
        ) : null}
        {c.dispatchError ? (
          <Alert tone="destructive" title="Could not queue email">
            {c.dispatchError}
          </Alert>
        ) : null}

        <SelectField
          id={`${c.baseId}-op-type`}
          label="Operational email type"
          required
          value={c.opEmailType}
          onChange={(e) => c.handleOpTypeChange(e.target.value as ManualEmailType)}
        >
          <EmailTypeOptgroups />
        </SelectField>

        <Alert tone="info" title="Data state requirements">
          {c.opSpec.precondition}
        </Alert>

        {c.opSpec.supportsAudience ? (
          <div className="field">
            <span className="field-label">Send scope</span>
            <div className="flex flex-wrap gap-4 mt-1">
              <label className="flex items-center gap-2 text-sm cursor-pointer">
                <input
                  type="radio"
                  name={`${c.baseId}-scope`}
                  value="single_user"
                  checked={c.opScope === 'single_user'}
                  onChange={() => {
                    c.setOpScope('single_user');
                    c.setDispatchError(null);
                  }}
                />
                <span>One recipient</span>
              </label>
              <label className="flex items-center gap-2 text-sm cursor-pointer">
                <input
                  type="radio"
                  name={`${c.baseId}-scope`}
                  value="event_audience"
                  checked={c.opScope === 'event_audience'}
                  onChange={() => {
                    c.setOpScope('event_audience');
                    c.setOpUserError(null);
                    c.setDispatchError(null);
                  }}
                />
                <span>All eligible recipients of the event</span>
              </label>
            </div>
          </div>
        ) : null}

        {c.opSpec.requiresEvent ? (
          <SearchableEntityPicker
            id={`${c.baseId}-op-event`}
            label="Target event"
            searchPlaceholder="Search events by name..."
            emptyHint="No matching events."
            required
            selected={c.selectedEvent}
            error={c.opEventError ?? undefined}
            inputRef={eventPickerInputRef}
            onSelect={(ev) => {
              c.setSelectedEvent(ev);
              c.setOpEventError(null);
              c.setDispatchError(null);
            }}
            fetchItems={c.fetchEvents}
            renderTitle={(ev) => ev.title}
            renderSubtitle={(ev) =>
              ev.status ? `ID: ${ev.id} • Status: ${ev.status}` : `ID: ${ev.id}`
            }
          />
        ) : null}

        {c.needsUserForOp ? (
          <SearchableEntityPicker
            id={`${c.baseId}-op-user`}
            label="Recipient"
            searchPlaceholder="Search users by name or email..."
            emptyHint="No matching users."
            required
            selected={c.selectedUser}
            error={c.opUserError ?? undefined}
            inputRef={userPickerInputRef}
            onSelect={(u) => {
              c.setSelectedUser(u);
              c.setOpUserError(null);
              c.setDispatchError(null);
            }}
            fetchItems={c.fetchUsers}
            renderTitle={(u) => u.name}
            renderSubtitle={(u) => `${u.email} • ID: ${u.id}`}
          />
        ) : null}

        {c.opSpec.optionalSubmission ? (
          <TextInput
            id={`${c.baseId}-op-submission-id`}
            label="Speaker proposal ID (optional)"
            placeholder="Speaker proposal UUID, if you need to specify one..."
            hint="Leave blank if the user has only one proposal in this event."
            value={c.submissionId}
            onChange={(e) => c.setSubmissionId(e.target.value)}
          />
        ) : null}
      </form>
    </div>
  );
}
