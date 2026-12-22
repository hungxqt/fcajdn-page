/** English labels of the contribution codes the admin API returns (design 4.2, 4.7). */

export const KIND_LABELS: Record<string, string> = {
  event_attendance: "Event attendance",
  qa_question: "Q&A question",
  topic_proposal: "Topic proposal",
  co_speaker_talk: "Co-speaker talk",
  speaker_talk: "Main speaker talk",
  volunteer_task: "Volunteer task",
  organizer_duty: "Organizer duty",
  special_contribution: "Special contribution",
  adjustment: "Adjustment",
};

/** Kinds an admin may award by hand. */
export const MANUAL_KINDS = ["organizer_duty", "special_contribution"] as const;

/** Kinds that have automatic awards (re-score targets). */
export const AUTOMATIC_KINDS = [
  "event_attendance",
  "qa_question",
  "topic_proposal",
  "co_speaker_talk",
  "speaker_talk",
  "volunteer_task",
] as const;

export const ENTRY_TYPE_LABELS: Record<string, string> = {
  award: "Award",
  adjustment: "Adjustment",
  reversal: "Reversal",
};

export const OPERATION_TYPE_LABELS: Record<string, string> = {
  manual_award: "Manual award",
  adjustment: "Adjustment",
  reversal: "Reversal",
  replacement: "Replacement",
  credit_source: "Source credited",
  bulk_award: "Bulk award",
  rule_version: "Rule version",
  rescore: "Re-score",
};

export const SOURCE_TYPE_LABELS: Record<string, string> = {
  event_check_in: "Door check-in",
  event_participation: "Event participation",
  volunteer_assignment: "Volunteer assignment",
  event_question: "Q&A question",
  topic_request: "Topic request",
};

export const CONDITION_LABELS: Record<string, string> = {
  event_not_completed: "Event not completed",
  participation_not_approved: "Participation not approved",
  speaker_no_show: "Speaker did not attend",
  admin_sticky: "Changed by an admin",
  question_anonymous: "Anonymous question",
  question_not_approved: "Question not approved",
  topic_not_approved: "Topic not approved",
};

export const BULK_STATUS_LABELS: Record<string, string> = {
  will_award: "Will be awarded",
  excluded_self: "Excluded: your own record",
  already_awarded: "Already awarded",
  not_found: "Not found",
};

export function labelOf(map: Record<string, string>, code: string | null | undefined): string {
  if (!code) return "—";
  return map[code] ?? code.replace(/_/g, " ");
}
