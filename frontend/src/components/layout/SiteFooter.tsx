import { Link } from 'react-router-dom';
import { useCommunityFeatures } from '@/hooks/useCommunityFeatures';

export function SiteFooter() {
  const { leaderboardEnabled } = useCommunityFeatures();
  return (
    <footer className="border-t border-solid border-border-hairline bg-surface-base/95">
      <div className="mx-auto flex w-full max-w-(--layout-container-max) flex-col gap-3 px-ext-16 py-5 text-xs text-text-muted sm:flex-row sm:items-center sm:justify-between md:px-7 lg:px-ext-32">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="font-medium text-text-strong">FCAJ Da Nang</span>
          <span aria-hidden="true" className="hidden sm:inline">·</span>
          <span>AWS First Cloud AI Journey Da Nang community events portal</span>
        </div>
        <nav aria-label="Footer" className="flex flex-wrap items-center gap-4">
          <Link to="/impact" className="text-text-muted underline hover:text-text-strong">
            Community Impact
          </Link>
          {leaderboardEnabled ? (
            <Link to="/leaderboard" className="text-text-muted underline hover:text-text-strong">
              Leaderboard
            </Link>
          ) : null}
          <Link to="/certificates" className="text-text-muted underline hover:text-text-strong">
            Verify certificate
          </Link>
          <Link to="/privacy" className="text-text-muted underline hover:text-text-strong">
            Privacy Policy
          </Link>
          <Link to="/terms" className="text-text-muted underline hover:text-text-strong">
            Terms of Service
          </Link>
        </nav>
      </div>
    </footer>
  );
}
