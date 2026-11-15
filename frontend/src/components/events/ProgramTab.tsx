import { Clock, Mic } from 'lucide-react';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Alert } from '../ui/Alert';
import { Pagination } from '../ui/Pagination';
import type { ListResponse, PublicProgramItemView } from '../../types/api';

export function ProgramTab({
  program,
  loading,
  error,
  onPageChange,
}: {
  program: ListResponse<PublicProgramItemView> | null;
  loading: boolean;
  error: string | null;
  onPageChange: (page: number) => void;
}) {
  if (loading && !program) {
    return <LoadingState label="Đang tải chương trình diễn giả..." />;
  }

  if (error) {
    return <Alert tone="destructive">{error}</Alert>;
  }

  if (!program || program.data.length === 0) {
    return (
      <EmptyState
        title="Chưa có diễn giả công khai"
        description="Các chủ đề và diễn giả được duyệt sẽ hiển thị tại đây."
      />
    );
  }

  return (
    <div>
      <div className="flex flex-col gap-4">
        {program.data.map((item) => (
          <Card key={item.submission_id}>
            <div className="flex items-start justify-between gap-3 flex-wrap">
              <div>
                <h3 style={{ margin: 0, fontSize: 17, fontWeight: 600 }}>
                  {item.topic_title}
                </h3>
                <div className="flex items-center gap-2 mt-2 text-sm font-medium">
                  <Mic size={14} aria-hidden="true" />
                  <span>{item.speaker.name}</span>
                </div>
              </div>

              {item.estimated_duration_minutes ? (
                <Badge tone="neutral" className="tabular-nums">
                  <Clock size={12} aria-hidden="true" />
                  {item.estimated_duration_minutes} phút
                </Badge>
              ) : null}
            </div>

            {item.topic_description ? (
              <p className="text-muted mt-3" style={{ marginBottom: 0, whiteSpace: 'pre-line' }}>
                {item.topic_description}
              </p>
            ) : null}

            {item.speaker.bio ? (
              <div
                className="mt-3 text-sm text-subtle"
                style={{
                  borderTop: '1px solid var(--border-hairline)',
                  paddingTop: 10,
                }}
              >
                <span className="font-medium text-secondary">Giới thiệu diễn giả: </span>
                {item.speaker.bio}
              </div>
            ) : null}

            {item.tags.length > 0 ? (
              <div className="tag-list mt-3">
                {item.tags.map((tag) => (
                  <Badge key={tag} tone="outline">
                    #{tag}
                  </Badge>
                ))}
              </div>
            ) : null}
          </Card>
        ))}
      </div>

      <Pagination meta={program.meta} onPageChange={onPageChange} />
    </div>
  );
}
