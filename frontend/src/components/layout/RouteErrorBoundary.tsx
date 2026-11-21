import {
  Component,
  type ReactNode,
} from 'react';
import { Link } from 'react-router-dom';
import { Button } from '@/components/ui/Button';

const CHUNK_RELOAD_KEY = 'fcaj:route-chunk-auto-reloaded';

function isChunkLoadError(error: unknown): boolean {
  if (!(error instanceof Error)) return false;
  return /dynamically imported module|ChunkLoadError/i.test(`${error.name} ${error.message}`);
}

interface RouteErrorBoundaryProps {
  children: ReactNode;
  resetKey: string;
  reloadPage?: () => void;
}

interface RouteErrorBoundaryState {
  error: Error | null;
}

export class RouteErrorBoundary extends Component<
  RouteErrorBoundaryProps,
  RouteErrorBoundaryState
> {
  state: RouteErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): RouteErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error) {
    if (!isChunkLoadError(error)) return;

    try {
      if (window.sessionStorage.getItem(CHUNK_RELOAD_KEY)) return;
      window.sessionStorage.setItem(CHUNK_RELOAD_KEY, 'true');
      this.reloadPage();
    } catch {
      // Storage can be unavailable in privacy modes. Keep the visible recovery state.
    }
  }

  componentDidUpdate(previousProps: RouteErrorBoundaryProps) {
    if (this.state.error && previousProps.resetKey !== this.props.resetKey) {
      this.setState({ error: null });
    }
  }

  private reloadPage = () => {
    if (this.props.reloadPage) {
      this.props.reloadPage();
      return;
    }
    window.location.reload();
  };

  render() {
    if (!this.state.error) return this.props.children;

    return (
      <div className="route-loading-fallback">
        <div
          className="ui-flex w-full max-w-(--container-modal) ui-flex-col ui-gap-4 rounded-md bg-status-error-surface p-5 text-status-error-text"
          role="alert"
        >
          <p className="ui-m-0 text-sm">
            Could not load the page. Check your connection and try again.
          </p>
          <div className="ui-flex ui-flex-wrap ui-gap-3">
            <Button type="button" onClick={this.reloadPage}>
              Reload page
            </Button>
            <Button asChild variant="secondary">
              <Link to="/">Back to home</Link>
            </Button>
          </div>
        </div>
      </div>
    );
  }
}
