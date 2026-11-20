import { AUTH_SPECS, EVENT_SPECS, PARTICIPATION_SPECS, SYSTEM_SPECS } from './catalog';

export function EmailTypeOptgroups({ includePreviewOnly = false }: { includePreviewOnly?: boolean; }) {
  return (
    <>
      <optgroup label={`Tài khoản & Xác thực (${AUTH_SPECS.length})`}>
        {AUTH_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`Sự kiện chung (${EVENT_SPECS.length})`}>
        {EVENT_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`Đăng ký / Waitlist / Diễn giả (${PARTICIPATION_SPECS.length})`}>
        {PARTICIPATION_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      {includePreviewOnly ? (
        <optgroup label={`Thông báo hệ thống tự động (${SYSTEM_SPECS.length})`}>
          {SYSTEM_SPECS.map((item) => (
            <option key={item.value} value={item.value}>
              {item.label}
            </option>
          ))}
        </optgroup>
      ) : null}
    </>
  );
}
