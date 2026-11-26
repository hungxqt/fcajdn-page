import { EventChooser } from './EventChooser';
import { SelectedEventCheckIn } from './SelectedEventCheckIn';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function AdminCheckInView({ model }: { model: AdminCheckInModel }) {
  return (
    <div className="ui-flex ui-flex-col gap-2 sm:gap-7">
      <header className="ui-flex ui-flex-col ui-gap-2">
        <h1 className="ui-m-0 text-lg ui-font-semibold tracking-heading text-text-strong sm:text-5xl">Event check-in</h1>
        <p className="ui-m-0 max-w-3xl text-base max-sm:sr-only text-text-muted">
          Scan tickets, confirm results, and review the event check-in history.
        </p>
      </header>
      <EventChooser model={model} />
      <SelectedEventCheckIn model={model} />
    </div>
  );
}
