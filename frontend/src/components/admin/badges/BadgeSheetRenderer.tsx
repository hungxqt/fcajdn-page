import type { BadgeItemView, BadgeLayout } from '@/types/api';
import { BadgeCard } from './BadgeCard';
import { cardsPerPageForLayout } from './badgeLayouts';

function chunkItems<T>(items: T[], size: number): T[][] {
  if (items.length === 0) return [];
  const safeSize = Math.max(1, size);
  const pages: T[][] = [];
  for (let i = 0; i < items.length; i += safeSize) {
    pages.push(items.slice(i, i + safeSize));
  }
  return pages;
}

export function BadgeSheetRenderer({
  badges,
  eventTitle,
  layout,
  showSecondaryRole = true,
  portalMode = false,
}: {
  badges: BadgeItemView[];
  eventTitle: string;
  layout: BadgeLayout;
  showSecondaryRole?: boolean;
  portalMode?: boolean;
}) {
  const perPage = cardsPerPageForLayout(layout);
  const pages = chunkItems(badges, perPage);

  return (
    <div
      className={
        portalMode ? 'theme-paper badge-print-portal badge-print-sheet-root' : 'theme-paper badge-print-sheet-root'
      }
      data-badge-layout={layout}
      data-testid={portalMode ? 'badge-print-portal' : 'badge-sheet-renderer'}
    >
      {pages.map((pageItems, pageIndex) => (
        <div
          key={`badge-page-${pageIndex}`}
          className="badge-sheet-page"
          data-testid="badge-sheet-page"
          data-page-index={pageIndex}
        >
          {pageItems.map((badge) => (
            <BadgeCard
              key={badge.participation_id ?? badge.user_id}
              badge={badge}
              eventTitle={eventTitle}
              showSecondaryRole={showSecondaryRole}
            />
          ))}
        </div>
      ))}
    </div>
  );
}
