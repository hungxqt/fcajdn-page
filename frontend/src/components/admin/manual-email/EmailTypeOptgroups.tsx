import { AUTH_SPECS, EVENT_SPECS, PARTICIPATION_SPECS, SYSTEM_SPECS } from './catalog';

export function EmailTypeOptgroups({ includePreviewOnly = false }: { includePreviewOnly?: boolean; }) {
  const visible = (specs: typeof AUTH_SPECS) =>
    includePreviewOnly ? specs : specs.filter((item) => !item.previewOnly);
  const authSpecs = visible(AUTH_SPECS);
  const eventSpecs = visible(EVENT_SPECS);
  const participationSpecs = visible(PARTICIPATION_SPECS);

  return (
    <>
      <optgroup label={`Account & verification (${authSpecs.length})`}>
        {authSpecs.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`General events (${eventSpecs.length})`}>
        {eventSpecs.map((item) => (
          <option key={item.value} value={item.value}>
            {item.label}
          </option>
        ))}
      </optgroup>
      <optgroup label={`Registrations / Waitlist / Speakers (${participationSpecs.length})`}>
        {participationSpecs.map((item) => (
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
