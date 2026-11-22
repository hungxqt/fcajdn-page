import { Pagination } from '../ui/Pagination';
import { AgendaList } from './AgendaList';
import type { ListResponse, PublicProgramItemView } from '../../types/api';

export function ProgramTab({
  eventId,
  program,
  loading,
  error,
  onPageChange,
  onRetry,
}: {
  eventId?: string;
  eventStartsAt?: string | null;
  eventEndsAt?: string | null;
  program: ListResponse<PublicProgramItemView> | null;
  loading: boolean;
  error: string | null;
  onPageChange: (page: number) => void;
  onRetry?: () => void;
}) {
  return (
    <div className="ui-flex ui-flex-col ui-gap-4">
      <AgendaList
        eventId={eventId ?? ''}
        program={program}
        loading={loading}
        error={error}
        onRetry={onRetry ?? (() => undefined)}
      />
      {program ? <Pagination meta={program.meta} onPageChange={onPageChange} /> : null}
    </div>
  );
}
