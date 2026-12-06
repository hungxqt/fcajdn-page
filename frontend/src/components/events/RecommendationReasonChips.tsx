import {
  Bookmark,
  Clock,
  History,
  Mic,
  Sparkles,
  Tag,
  ThumbsUp,
  TrendingUp,
  Users,
  type LucideIcon,
} from 'lucide-react';
import type { RecommendationReasonKind, RecommendationReasonView } from '@/types/api';

const REASON_ICONS: Record<RecommendationReasonKind, LucideIcon> = {
  followed_series: Bookmark,
  followed_topic: Tag,
  profile_interest: Sparkles,
  past_attendance: History,
  topic_voted: ThumbsUp,
  cfp_speaker_match: Mic,
  upcoming_soon: Clock,
  seats_limited: Users,
  popular_fallback: TrendingUp,
};

export interface RecommendationReasonChipsProps {
  reasons: RecommendationReasonView[];
  maxChips?: number;
}

export function RecommendationReasonChips({
  reasons,
  maxChips = 3,
}: RecommendationReasonChipsProps) {
  const visible = reasons.slice(0, maxChips);
  if (visible.length === 0) return null;

  return (
    <ul
      className="ui-m-0 ui-flex ui-flex-wrap ui-gap-2 p-0 list-none"
      aria-label="Recommendation reasons"
      data-slot="recommendation-reasons"
    >
      {visible.map((reason) => {
        const Icon = REASON_ICONS[reason.kind];
        return (
          <li
            key={`${reason.kind}:${reason.label}`}
            data-slot="recommendation-reason-chip"
            data-reason-kind={reason.kind}
            className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-solid border-border-hairline bg-surface-muted px-2.5 py-1 text-xs font-medium leading-tight text-text-default"
          >
            <Icon className="size-3.5 shrink-0 text-text-muted" aria-hidden="true" />
            <span className="break-words">{reason.label}</span>
          </li>
        );
      })}
    </ul>
  );
}
