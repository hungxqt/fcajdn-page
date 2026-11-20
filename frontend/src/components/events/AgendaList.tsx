import { Clock3, Download, MapPin } from 'lucide-react';
import { useRef, useState } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card, Badge } from '../ui/Card';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize, formatSessionTimeSlot } from '../../lib/format';
import { extractPresignedDownloadUrl, getProgramSharedSlideDownloadUrl } from '../../lib/submissionFilesApi';
import type { ListResponse, PublicProgramItemView } from '../../types/api';

interface AgendaListProps {
  eventId: string;
  program: ListResponse<PublicProgramItemView> | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
}

export function AgendaList({ eventId, program, loading, error, onRetry }: AgendaListProps) {
  const downloadingRef = useRef(new Set<string>());
  const [downloading, setDownloading] = useState<Set<string>>(new Set());
  const [slideErrors, setSlideErrors] = useState<Record<string, string>>({});

  const downloadSlide = async (item: PublicProgramItemView) => {
    if (downloadingRef.current.has(item.submission_id)) return;
    downloadingRef.current.add(item.submission_id);
    setDownloading(new Set(downloadingRef.current));
    setSlideErrors((current) => ({ ...current, [item.submission_id]: '' }));
    try {
      const response = await getProgramSharedSlideDownloadUrl(eventId, item.submission_id);
      const url = extractPresignedDownloadUrl(response);
      if (!url) throw new Error('Không nhận được liên kết tải tài liệu từ máy chủ.');
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (downloadError) {
      setSlideErrors((current) => ({
        ...current,
        [item.submission_id]: getFriendlyErrorMessage(downloadError),
      }));
    } finally {
      downloadingRef.current.delete(item.submission_id);
      setDownloading(new Set(downloadingRef.current));
    }
  };

  if (loading && !program) {
    return (
      <div className="ui-flex ui-flex-col ui-gap-4" aria-label="Đang tải chương trình">
        {[0, 1].map((item) => (
          <div key={item} className="h-32 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <Alert tone="destructive">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <span>{error}</span>
          <Button variant="outline" size="sm" onClick={onRetry}>Tải lại</Button>
        </div>
      </Alert>
    );
  }

  if (!program || program.data.length === 0) {
    return <p className="ui-m-0 text-text-muted">Chương trình sẽ được cập nhật.</p>;
  }

  return (
    <ol className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-4 p-0" data-slot="agenda-list">
      {program.data.map((item) => {
        const time = item.session_starts_at && item.session_ends_at
          ? formatSessionTimeSlot(item.session_starts_at, item.session_ends_at, true)
          : 'Chưa xếp khung giờ';
        return (
          <li key={item.submission_id}>
            <Card className="ui-flex ui-flex-col ui-gap-4">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-sm text-text-muted">
                <span className="ui-flex ui-items-center ui-gap-2 font-mono tabular-nums">
                  <Clock3 className="size-ext-16" aria-hidden="true" />{time}
                </span>
                {item.session_room ? (
                  <Badge tone="outline"><MapPin className="size-3" aria-hidden="true" />{item.session_room}</Badge>
                ) : null}
                {item.estimated_duration_minutes ? (
                  <Badge tone="neutral">{item.estimated_duration_minutes} phút</Badge>
                ) : null}
              </div>
              <div>
                <h3 className="ui-m-0 break-words text-xl font-semibold tracking-heading-md text-text-strong">{item.topic_title}</h3>
                <p className="ui-mt-2 ui-m-0 text-sm font-medium text-text-default">{item.speaker.name}</p>
              </div>
              {item.topic_description ? <SafeMarkdown content={item.topic_description} /> : null}
              {item.tags.length ? (
                <div className="ui-flex ui-flex-wrap ui-gap-2">{item.tags.map((tag) => <Badge key={tag}>#{tag}</Badge>)}</div>
              ) : null}
              {item.shared_slide ? (
                item.shared_slide.can_download ? (
                  <Button
                    variant="outline"
                    size="sm"
                    className="self-start"
                    loading={downloading.has(item.submission_id)}
                    onClick={() => void downloadSlide(item)}
                  >
                    <Download className="size-ext-16" aria-hidden="true" />
                    Tải tài liệu ({item.shared_slide.file_kind.toUpperCase()} · {formatFileSize(item.shared_slide.size_bytes)})
                  </Button>
                ) : <p className="ui-m-0 text-sm text-text-muted">Tài liệu trình bày dành cho người tham dự đã xác nhận</p>
              ) : null}
              {slideErrors[item.submission_id] ? <Alert tone="destructive">{slideErrors[item.submission_id]}</Alert> : null}
            </Card>
          </li>
        );
      })}
    </ol>
  );
}
