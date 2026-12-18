import { Pagination } from '../ui/Pagination';
import { AgendaList } from './AgendaList';
import type { AgendaItemView, ListResponse, PublicProgramItemView } from '../../types/api';

export function ProgramTab({
  eventId,
  program,
  agendaItems,
  loading,
  error,
  onPageChange,
  onRetry,
  allowCalendarExport,
}: {
  eventId?: string;
  eventStartsAt?: string | null;
  eventEndsAt?: string | null;
  program: ListResponse<PublicProgramItemView> | null;
  agendaItems?: AgendaItemView[];
  loading: boolean;
  error: string | null;
  onPageChange: (page: number) => void;
  onRetry?: () => void;
  allowCalendarExport?: boolean;
}) {
  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <AgendaList
        eventId={eventId ?? ''}
        program={program}
        agendaItems={agendaItems}
        loading={loading}
        error={error}
        onRetry={onRetry ?? (() => undefined)}
        allowCalendarExport={allowCalendarExport}
      />
      {program ? <Pagination meta={program.meta} onPageChange={onPageChange} /> : null}
    </div>
  );
}
