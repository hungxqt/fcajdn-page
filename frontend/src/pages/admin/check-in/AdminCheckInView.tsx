import { EventChooser } from './EventChooser';
import { SelectedEventCheckIn } from './SelectedEventCheckIn';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function AdminCheckInView({ model }: { model: AdminCheckInModel }) {
  return (
    <div className="ui-flex ui-flex-col gap-7">
      <header className="ui-flex ui-flex-col ui-gap-2">
        <p className="ui-m-0 ui-text-xs uppercase tracking-wider text-text-muted">Vận hành tại cổng</p>
        <h1 className="ui-m-0 text-2xl ui-font-semibold tracking-heading text-text-strong sm:text-5xl">Check-in sự kiện</h1>
        <p className="ui-m-0 max-w-3xl text-base text-text-muted">
          Quét vé, xác nhận kết quả và theo dõi lịch sử điểm danh của sự kiện.
        </p>
      </header>
      <EventChooser model={model} />
      <SelectedEventCheckIn model={model} />
    </div>
  );
}
