import { Component, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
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
  const title = isChunkError ? 'App updated — reload required' : 'Could not display this view';
  const message = isChunkError
    ? 'A newer version of this page was deployed. Reload to load the latest assets.'
    : 'An unexpected error occurred while loading this page.';

  return (
    <Card>
      <Alert tone="destructive" title={title}>
        <p className="m-0">{message}</p>
      </Alert>
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <Button
          type="button"
          variant="primary"
          onClick={() => {
            if (typeof window !== 'undefined') {
              window.location.reload();
            }
          }}
        >
          Reload page
        </Button>
        <Button asChild variant="secondary">
          <Link to="/events">Back to events</Link>
        </Button>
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
