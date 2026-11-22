import { Component, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { useI18n } from '../../i18n/I18nContext';
import { attemptSingleChunkReload, isChunkLoadError } from '../../lib/lazyRoute';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';

export interface ChunkErrorBoundaryProps {
  resetKey: string;
  children: ReactNode;
}

interface ChunkErrorBoundaryState {
  hasError: boolean;
  isChunkError: boolean;
}

function ChunkErrorFallback({ isChunkError }: { isChunkError: boolean }) {
  const { t } = useI18n();
  const title = isChunkError ? t('chunkError.chunkTitle') : t('chunkError.errorTitle');
  const message = isChunkError ? t('chunkError.chunkDesc') : t('chunkError.errorDesc');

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
          {t('chunkError.reloadPage')}
        </Button>
        <Link to="/events" className="btn btn-secondary">
          {t('chunkError.backToEvents')}
        </Link>
      </div>
    </Card>
  );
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

    return <ChunkErrorFallback isChunkError={this.state.isChunkError} />;
  }
}
