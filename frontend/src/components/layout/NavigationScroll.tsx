import { Component, type ReactNode } from 'react';
import { useLocation, useNavigationType, type Location, type NavigationType } from 'react-router-dom';

type Props = {
  location: Location;
  navigationType: NavigationType;
  children: ReactNode;
};
type Position = { left: number; top: number };

class ScrollRestoration extends Component<Props> {
  private positions = new Map<string, Position>();
  private nativeRestoration = window.history.scrollRestoration;
  private cancelRestore?: () => void;

  componentDidMount() {
    window.history.scrollRestoration = 'manual';
  }

  componentWillUnmount() {
    this.cancelRestore?.();
    window.history.scrollRestoration = this.nativeRestoration;
  }

  // Capture before React replaces the outgoing DOM and the browser can clamp its scroll.
  getSnapshotBeforeUpdate({ location }: Props): null {
    if (location.key !== this.props.location.key) {
      this.positions.set(location.key, { left: window.scrollX, top: window.scrollY });
    }
    return null;
  }

  componentDidUpdate({ location: previous }: Props) {
    const { location, navigationType } = this.props;
    if (location.key === previous.key) return;
    this.cancelRestore?.();

    const saved = navigationType === 'POP' ? this.positions.get(location.key) : undefined;
    if (saved) {
      this.restorePosition(saved);
      return;
    }

    if (location.hash && (location.hash !== previous.hash || location.pathname !== previous.pathname)) {
      const fragment = location.hash.slice(1);
      let id = fragment;
      try {
        id = decodeURIComponent(fragment);
      } catch {
        // A malformed escape still allows an exact ID match.
      }
      const anchor = document.getElementById(id);
      if (anchor) {
        anchor.scrollIntoView?.({ block: 'start' });
        return;
      }
    }

    if (location.pathname !== previous.pathname) {
      window.scrollTo({ left: 0, top: 0, behavior: 'instant' });
    }
  }

  private restorePosition(position: Position) {
    const restore = () => window.scrollTo({ ...position, behavior: 'instant' });
    restore();

    // Lists loaded after navigation may initially be too short for their saved position.
    const canReachPosition = () =>
      (document.scrollingElement ?? document.documentElement).scrollHeight >= window.innerHeight + position.top;
    if (!position.top || canReachPosition() || typeof ResizeObserver === 'undefined') return;

    const userEvents = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;
    const observer = new ResizeObserver(() => {
      restore();
      if (canReachPosition()) cancel();
    });
    const cancel = () => {
      observer.disconnect();
      for (const event of userEvents) window.removeEventListener(event, cancel);
      this.cancelRestore = undefined;
    };
    this.cancelRestore = cancel;
    observer.observe(document.body);
    for (const event of userEvents) window.addEventListener(event, cancel, { passive: true });
  }

  render() {
    return this.props.children;
  }
}

export function NavigationScroll({ children }: { children: ReactNode }) {
  const location = useLocation();
  const navigationType = useNavigationType();
  return (
    <ScrollRestoration location={location} navigationType={navigationType}>
      {children}
    </ScrollRestoration>
  );
}
