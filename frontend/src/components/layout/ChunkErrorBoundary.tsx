import { Component, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { attemptSingleChunkReload, isChunkLoadError } from '../../lib/lazyRoute';

export interface ChunkErrorBoundaryProps {
  resetKey: string;
  children: ReactNode;
}

interface ChunkErrorBoundaryState {
  hasError: boolean;
  isChunkError: boolean;
}

export class ChunkErrorBoundary extends Component<
  ChunkErrorBoundaryProps,
  ChunkErrorBoundaryState
> {
  constructor(props: ChunkErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, isChunkError: false };
  }

  static getDerivedStateFromError(error: unknown): ChunkErrorBoundaryState {
    return {
      hasError: true,
      isChunkError: isChunkLoadError(error),
    };
  }

  componentDidCatch(error: unknown): void {
    if (isChunkLoadError(error) && typeof window !== 'undefined') {
      attemptSingleChunkReload(window.location.pathname);
    }
  }

  componentDidUpdate(prevProps: ChunkErrorBoundaryProps): void {
    if (prevProps.resetKey !== this.props.resetKey && this.state.hasError) {
      this.setState({ hasError: false, isChunkError: false });
    }
  }

  render(): ReactNode {
    if (!this.state.hasError) {
      return this.props.children;
    }

    const title = this.state.isChunkError
      ? 'Không thể tải trang'
      : 'Đã xảy ra lỗi hiển thị';
    const message = this.state.isChunkError
      ? 'Phiên bản ứng dụng vừa được cập nhật hoặc kết nối mạng bị gián đoạn. Vui lòng tải lại trang để tiếp tục.'
      : 'Không thể hiển thị nội dung này lúc này. Vui lòng tải lại trang hoặc quay lại danh sách sự kiện.';

    return (
      <Card>
        <Alert tone="destructive" title={title}>
          <p className="m-0">{message}</p>
        </Alert>
        <div className="flex flex-wrap items-center gap-2 mt-4">
          <Button
            type="button"
            variant="primary"
            onClick={() => {
              if (typeof window !== 'undefined') {
                window.location.reload();
              }
            }}
          >
            Tải lại trang
          </Button>
          <Link to="/events" className="btn btn-secondary">
            Quay lại Sự kiện
          </Link>
        </div>
      </Card>
    );
  }
}
