# Community Contribution System and Global Community Leaderboard: business specification

> **Status (2026-12-20):** approved by the owner (request record Parts A-C, Part C binding). Implementation is in progress on `feat/community-leaderboard`; nothing is merged or deployed. Architecture decision: ADR-056 in `docs/SYSTEM_DESIGN.md` section 17. This document states the business rules; the technical design (tables, endpoints, tests) is tracked with the implementation and summarized in the architecture docs when it lands.

This is a new feature. Before it, the platform had no points, ledger or leaderboard, and two earlier plans excluded them (`phase-02/01-live-polls-mini-quizzes.md` line 21, `phase-02/05-discovery-referral-attribution.md` line 22). The owner's decision of 2026-12-20 brings them into scope and supersedes those exclusions (ADR-056).

## Glossary

| Term | Meaning |
|---|---|
| Ledger | the insert-only list of point rows (`contribution_entries`); the only source of truth for points |
| Row | one ledger entry: an award, an adjustment, or a reversal |
| Award | positive points for one contribution of one kind |
| Adjustment | an admin's signed correction or bonus that is not a contribution kind |
| Reversal | a row that cancels exactly one earlier row; it carries the earlier row's contribution time |
| Source | the record that proves an automatic award (a check-in, a participation, a volunteer assignment, a question, a topic proposal) |
| Contribution time | when the activity happened; decides the month and year a row counts in |
| Publicly eligible | active account, public profile on, leaderboard opt-in on |
| Total | the sum of a member's rows in a period, reversals included |

## Final rules (authoritative)

### 1. Ledger

1. Points exist only as ledger rows. Totals, ranks, breakdowns, trends and histories are computed from the ledger.
2. A recorded row is never changed or deleted. A mistake is corrected by a reversal, an adjustment, or a replacement (a reversal plus a new row in one step).
3. Each row keeps: member, kind, signed points, source (for automatic awards), event (with a title snapshot), contribution time, recording time, public description, internal reason, who created it (a named admin, or the system), evidence, the row it reverses or replaces, the scoring rule used, and the backfill run when it came from the backfill.
4. Retries, duplicate requests, concurrent updates, offline check-in sync, repeated status changes, backfill reruns and scheduler reruns never add a second award for the same source.

### 2. Scoring table

Starting values (configuration, not code):

| Kind | Points | Recorded |
|---|---:|---|
| Event attendance (valid check-in) | 10 | automatic |
| Q&A question confirmed valuable | 2 | automatic |
| Approved topic proposal | 5 | automatic |
| Co-speaker completed talk | 30 | automatic |
| Main speaker completed talk | 50 | automatic |
| Volunteer completed task | 25 | automatic |
| Organizer fulfilled responsibilities | 40 | admin, one member or bulk per event |
| Special contribution | decided by the admin (1 to 1,000) | admin |
| Adjustment | -1,000 to 1,000, not 0 | admin |

5. Each kind can be enabled or disabled and has effective-dated values. A new value applies to activities whose contribution time is at or after the new value's start; rows already recorded never change.
6. Re-scoring history is a deliberate admin action for one automatic kind: the admin sets a past start date and a value, reviews a preview (rows, members, point change), confirms, and the system replaces the affected awards with reversal and award pairs. It is audited.

### 3. What earns automatic points

An activity earns automatic points only when someone other than the member confirmed it in a record the platform already trusts. Event-bound activities count only once the event is **completed** (a completed event can no longer be cancelled).

| Kind | Counts when | Contribution time |
|---|---|---|
| Event attendance | the member has a check-in at the completed event (QR scan, manual code, staff search or offline sync). Staff cannot check themselves in | the check-in's scan time |
| Main speaker talk | the speaker participation is approved, the event is completed, and the speaker is not a no-show. A no-show is the existing tracking rule: the event used door check-in, the speaker had a ticket and no check-in. Online events (no door check-in) need approval and completion only, as for speaker certificates | the event start |
| Co-speaker talk | the co-speaker participation is approved (it exists only while an accepted invitation sits on an approved talk), the event is completed, not a no-show (same rule) | the event start |
| Volunteer task | an organizer marked the assignment completed (volunteers cannot complete their own), the event is completed | the event start |
| Q&A question | an admin other than the author marked it answered, it is not anonymous, the event is completed | when the question was asked |
| Topic proposal | an admin other than the author moved it to "accepted for CFP" or "scheduled" | the approval time |

7. Nothing else earns automatic points: registrations, staff assignments, certificates, badges, feedback, polls, reactions, recaps, resources, referrals and check-in staffing do not.
8. Certificates never add points: they restate the attendance or the talk already counted.
9. Anonymous questions are never credited, so crediting cannot reveal who asked them.
10. Organizer duty has no completion record in the platform, so it is awarded by an admin (bulk per event with a preview).

### 4. Combining roles in one event

11. A member gets at most one of: main speaker talk (50), co-speaker talk (30), event attendance (10), the highest that applies. Speaking includes being present, and the same check-in proves both.
12. Volunteer task and organizer duty add to that. Each completed volunteer assignment counts once (the platform allows one per event and person); at most one organizer duty per member and event. The bulk organizer preview shows who already has volunteer points so the admin can decide.
13. Each credited question and each approved topic counts separately.
14. Special contributions and adjustments follow the admin's decision.

### 5. When a source stops counting

15. If a source stops qualifying (a question is reopened or hidden, a topic goes back to open, an event is deleted), the system adds a reversal of the award. If it qualifies again, the system adds a new award. History is never deleted.
16. Archiving or merging a topic after approval keeps the award.
17. Deleting an event reverses its automatic awards. Admin-recorded rows linked to it stay (they have their own reason and evidence) and keep the event title.
18. If an admin reverses an automatic award, the system does not re-create it. An admin can credit the source again explicitly; the same action can credit a talk that has no door evidence (for example a remote speaker at a hybrid event).
19. A system reversal is always recorded in full, even when it makes the member's total negative. The member then drops off the boards, sees the negative total, and appears in the admins' negative-balance list.

### 6. Admin operations

20. Admins can: view any member's total and full history, record a contribution (organizer duty, special contribution), add or deduct points, reverse a row, replace a row, credit a source, bulk-award one kind to selected people of a completed event after a preview, manage the scoring rules, re-score history, and review the operation and audit history.
21. Access is least privilege. No admin has it by default. An operator grants one of three capabilities to a named admin with a command-line task and a reason: **view** (read everything, including internal reasons and evidence), **manage** (view plus every point operation), **configure** (view plus scoring rules and re-scoring). Losing the admin role removes the capabilities.
22. Admins cannot record, adjust, reverse, replace or credit rows for themselves; a bulk award skips the acting admin. Points an admin earns from their own verified activities are recorded normally.
23. Every admin operation needs a fresh identity check (step-up), an internal reason, and is written to the admin audit log.
24. An admin operation that lowers a member's all-time total is refused if the total would end below zero. Operations that raise it are always allowed.

### 7. Evidence

25. Evidence is optional: up to three items per operation, each a file or a reference link.
26. Files go to the existing private storage: PDF, PNG, JPEG or WebP, at most 10 MiB, with content checks; images are re-encoded, which removes embedded metadata. They are downloadable only by admins with a contribution capability.
27. Links must be https to a public host. The platform never opens or downloads them.
28. Evidence, internal reasons, who made an adjustment, and audit data are visible only to admins with a contribution capability. Public pages and the member's own view show the public description only.

### 8. Who appears publicly

29. A member appears on the leaderboard and has a public contribution page only when the account is active, the public profile is on, and the new setting "Show me on the community leaderboard" is on. The setting is off until the member turns it on.
30. Turning it on makes public: name, avatar, total, rank, events contributed, the breakdown by kind and the contribution history (event titles and activity types), even for activities hidden on the profile. Question texts never appear.
31. Members who are not listed keep earning points and can see their own total and history. They are never shown a hypothetical rank.
32. Suspended or deactivated accounts drop off the boards and keep their history.

### 9. Ranking

33. Global rank is the position among publicly eligible members with a total above zero in the selected period.
34. Order: higher total first; then whoever reached their current total earlier; then the member's internal id. Every member has exactly one rank, so the podium never has two firsts. The same rule serves the podium, the list, "My ranking" and the contribution page.
35. "Reached their current total": the start of the final stretch during which the member has held at least that total. A reversal counts at the reversed row's time, so a cancelled award never counted. Examples: +60 in January and -10 in March gives 50, reached in January; +10 in January, -10 in February and +10 in March gives 10, reached in March.
36. Periods: all time (default), a calendar year, a calendar month, with boundaries in Asia/Ho_Chi_Minh time, by contribution time. A reversal counts in the period of the row it cancels and keeps its own recording time for audit.
37. The board does not reorder while someone reads it. When results change, a notice offers a refresh, and the page shows when its data was last updated. Pages of one view read the same snapshot, so ranks do not shift between pages.

### 10. Leaderboard and contribution pages

38. Leaderboard (`/leaderboard`): title "Community Leaderboard" with one sentence on what points mean, period selector, update time, "How points work"; a podium of up to three (2-1-3 on desktop, bottom-aligned, first place 15-20% taller; on mobile first place full width with second and third below); the list from rank 4 with server-side pages of 25; "My ranking" for signed-in members. Fewer than three ranked members show only the real places; nobody is invented.
39. Contribution page (`/members/:memberId/contributions`): the member profile header (avatar left) with rank and total, a back link that restores the previous board view, total, rank, events contributed, a breakdown by kind (shares over counted positive points, adjustments listed separately), a monthly trend over 12 or 24 months, and the paginated history. Public visitors see the rows that count (they add up to the total); the member also sees reversed rows, struck through and labelled.
40. Gold, silver and bronze are a documented design-system exception, limited to avatar rings, rank numerals and a small honor mark, with contrast-checked Light and Ink values. No glow, metallic gradients, shimmer, decorative shadows, glass, hover elevation, confetti or gaming effects. Three motions only: a one-time staggered entrance of the podium, a light counter on the three podium totals (the real value is always available to screen readers), and a page transition between the board and a contribution page; all off under reduced motion.

### 11. Backfill and rollout

41. A backfill credits activities from before launch by the same rules: it has a dry run with per-kind counts and skip reasons, works in batches, resumes after interruption, never changes source records, uses the real contribution times, and adds nothing when run again.
42. A consistency task compares the rules with the ledger; it runs every 30 minutes in repair mode for recent events and can report on all history.
43. The public pages stay off in production until the operator has run the backfill dry run, the backfill and the consistency check, then turns them on (`COMMUNITY_LEADERBOARD_ENABLED`). The ledger and admin tools work while they are off.

### 12. Out of scope

Levels, tiers or rank badges from points; per-event or team boards; rewards; notifications about rank changes; a daily activity heatmap; in-app management of contribution capabilities; any change to existing activity lifecycles.

## Open questions

None. The eight points left open by the owner are decided in ADR-056.
