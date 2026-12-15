import {
  CalendarClock,
  ClipboardList,
  FlaskConical,
  FolderOpen,
  HandHelping,
  Handshake,
  Images,
  ListChecks,
  Mail,
  MessageSquareText,
  Mic,
  Radio,
  ShieldCheck,
  Sparkles,
  TrendingUp,
  Users,
  Video,
  type LucideIcon,
} from "lucide-react";
import type { AdminEventTab } from "./useAdminEventDetail";

export interface EventSectionItem {
  key: AdminEventTab;
  label: string;
  icon: LucideIcon;
  overdueCount?: number;
}

export interface EventSectionGroup {
  id: "people" | "program" | "live" | "post-event";
  label: string;
  items: EventSectionItem[];
}

export function getVisibleEventSectionGroups({
  isAdmin,
  canManagePartners,
  submissionsCount,
  prepOverdueCount,
}: {
  isAdmin: boolean;
  canManagePartners: boolean;
  submissionsCount: number;
  prepOverdueCount?: number | null;
}): EventSectionGroup[] {
  const overdue =
    typeof prepOverdueCount === "number" && prepOverdueCount > 0
      ? prepOverdueCount
      : undefined;

  const peopleItems: EventSectionItem[] = [
    { key: "attendees", label: "Attendees", icon: Users },
    {
      key: "submissions",
      label: `Speaker proposals (${submissionsCount})`,
      icon: Mic,
    },
    ...(canManagePartners
      ? [{ key: "volunteers" as const, label: "Volunteers", icon: HandHelping }]
      : []),
    ...(isAdmin
      ? [{ key: "staff" as const, label: "Event staff", icon: ShieldCheck }]
      : []),
  ];

  const programItems: EventSectionItem[] = [
    { key: "agenda", label: "Agenda", icon: CalendarClock },
    { key: "intake", label: "Intake questions", icon: ClipboardList },
    ...(canManagePartners
      ? [
          {
            key: "prep-checklist" as const,
            label: "Prep checklist",
            icon: ListChecks,
            overdueCount: overdue,
          },
          {
            key: "lab-checklist" as const,
            label: "Lab checklist",
            icon: FlaskConical,
          },
          { key: "sponsors" as const, label: "Sponsors", icon: Handshake },
        ]
      : []),
  ];

  const liveItems: EventSectionItem[] = [
    { key: "notifications", label: "Email notifications", icon: Mail },
    { key: "live", label: "Live Q&A & map", icon: Radio },
    { key: "lucky-draw", label: "Lucky Draw", icon: Sparkles },
  ];

  const postEventItems: EventSectionItem[] = [
    { key: "feedback", label: "Feedback", icon: MessageSquareText },
    { key: "recap", label: "Recap & recording", icon: Video },
    ...(canManagePartners
      ? [
          { key: "photos" as const, label: "Photos", icon: Images },
          { key: "resources" as const, label: "Resources", icon: FolderOpen },
          {
            key: "attribution" as const,
            label: "Attribution",
            icon: TrendingUp,
          },
        ]
      : []),
  ];

  return [
    { id: "people" as const, label: "People", items: peopleItems },
    { id: "program" as const, label: "Program & setup", items: programItems },
    { id: "live" as const, label: "Live & comms", items: liveItems },
    { id: "post-event" as const, label: "Post-event", items: postEventItems },
  ].filter((group) => group.items.length > 0);
}
