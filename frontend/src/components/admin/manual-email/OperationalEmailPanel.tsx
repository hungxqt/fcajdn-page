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
          <Alert tone="success" title="Đã xếp hàng gửi email">
            {c.dispatchSuccess}
          </Alert>
        ) : null}
        {c.dispatchError ? (
          <Alert tone="destructive" title="Không thể xếp hàng gửi email">
            {c.dispatchError}
          </Alert>
        ) : null}

        <SelectField
          id={`${c.baseId}-op-type`}
          label="Loại email nghiệp vụ"
          required
          value={c.opEmailType}
          onChange={(e) => c.handleOpTypeChange(e.target.value as ManualEmailType)}
        >
          <EmailTypeOptgroups />
        </SelectField>

        <Alert tone="info" title="Điều kiện trạng thái dữ liệu">
          {c.opSpec.precondition}
        </Alert>

        {c.opSpec.supportsAudience ? (
          <div className="field">
            <span className="field-label">Phạm vi gửi</span>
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
                <span>Một người nhận</span>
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
                <span>Toàn bộ người đủ điều kiện của sự kiện</span>
              </label>
            </div>
          </div>
        ) : null}

        {c.opSpec.requiresEvent ? (
          <SearchableEntityPicker
            id={`${c.baseId}-op-event`}
            label="Sự kiện mục tiêu"
            searchPlaceholder="Tìm sự kiện theo tên..."
            emptyHint="Không tìm thấy sự kiện phù hợp."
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
              ev.status ? `ID: ${ev.id} • Trạng thái: ${ev.status}` : `ID: ${ev.id}`
            }
          />
        ) : null}

        {c.needsUserForOp ? (
          <SearchableEntityPicker
            id={`${c.baseId}-op-user`}
            label="Người nhận"
            searchPlaceholder="Tìm người dùng theo tên hoặc email..."
            emptyHint="Không tìm thấy người dùng phù hợp."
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
            label="Mã đề xuất diễn giả (tùy chọn)"
            placeholder="UUID đề xuất diễn giả nếu cần chỉ định rõ..."
            hint="Để trống nếu người dùng chỉ có một đề xuất trong sự kiện này."
            value={c.submissionId}
            onChange={(e) => c.setSubmissionId(e.target.value)}
          />
        ) : null}
      </form>
    </div>
  );
}
