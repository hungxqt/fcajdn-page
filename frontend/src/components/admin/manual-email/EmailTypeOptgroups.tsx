import { AUTH_SPECS, EVENT_SPECS, PARTICIPATION_SPECS, SYSTEM_SPECS } from './catalog';

export function EmailTypeOptgroups({ includePreviewOnly = false }: { includePreviewOnly?: boolean; }) {
  return (
    <>
      <optgroup label={`Account & verification (${AUTH_SPECS.length})`}>
        {AUTH_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`General events (${EVENT_SPECS.length})`}>
        {EVENT_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`Registrations / Waitlist / Speakers (${PARTICIPATION_SPECS.length})`}>
        {PARTICIPATION_SPECS.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      {includePreviewOnly ? (
        <optgroup label={`Automatic system notifications (${SYSTEM_SPECS.length})`}>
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
