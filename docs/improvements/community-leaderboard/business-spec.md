# Community Contribution System and Global Community Leaderboard: business specification

> **Status (2026-12-22):**
>
> - **Approval.** The owner approved this specification (request record Parts A-C; Part C is binding). Revision 2 followed the first design review and added the owner's addendum of 2026-12-20 on runtime switches (section 12). Revision 3 follows the second design review: rules 28, 41, 43 and 49, and the Q&A row in section 3. Revision 4 follows the third design review and the implementation: rules 28, 30 and 41 (corrections R3-2, R3-3, R3-6 and R3-9 of ADR-057).
> - **Implementation.** Implemented and verified on `feat/community-leaderboard`. Nothing is merged or deployed.
> - **Related documents.** The architecture decision is ADR-057 in `docs/SYSTEM_DESIGN.md` section 17. This document states the business rules. The technical reference is `technical-reference.md`, next to this file, and the operator steps are in `docs/runbooks/community-leaderboard-rollout.md`.

This is a new feature. Before it, the platform had no points, ledger or leaderboard, and two earlier plans excluded them: `phase-02/01-live-polls-mini-quizzes.md` line 21 and `phase-02/05-discovery-referral-attribution.md` line 22. The owner's decision of 2026-12-20 brings them into scope and supersedes those exclusions (ADR-057). Referrals still earn no points.

## Glossary

| Term | Meaning |
|---|---|
| Ledger | the insert-only list of point rows (`contribution_entries`); the only source of truth for points |
| Row | one ledger entry: an award, an adjustment, or a reversal |
| Award | positive points for one contribution of one kind |
| Adjustment | an admin's signed correction or bonus that is not a contribution kind |
| Reversal | a row that cancels exactly one earlier row; it carries the earlier row's contribution time |
| Source | the record that proves an automatic award: a check-in, a participation, a volunteer assignment, a question, or a topic proposal |
| Contribution time | when the activity happened; it decides the month and year a row counts in |
| Publicly eligible | an active account, with the public profile on and the leaderboard opt-in on |
| Total | the sum of a member's rows in a period, reversals included |
| Presence award | the one award per member and event for being there: main speaker talk, co-speaker talk, or event attendance |

## Final rules (authoritative)

### 1. Ledger

1. Points exist only as ledger rows. Totals, ranks, breakdowns, trends and histories are computed from the ledger.
2. A recorded row is never changed or deleted. A mistake is corrected by a reversal, an adjustment, or a replacement (a reversal plus a new row in one step). When an event is deleted, its rows keep the event title but lose the link to the event.
3. Each row keeps:
   - the member, the kind and the signed points;
   - the source, for automatic awards;
   - the event, with a title snapshot;
   - the contribution time and the recording time;
   - a public description and an internal reason;
   - who created it: a named admin, or the system;
   - the evidence;
   - the row it reverses or replaces;
   - the scoring rule used;
   - the backfill run, when it came from the backfill.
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
| Organizer fulfilled responsibilities | 40 | by an admin, for one member or in bulk per event |
| Special contribution | decided by the admin (1 to 1,000) | by an admin |
| Adjustment | -1,000 to 1,000, not 0 | by an admin |

5. Each kind can be enabled or disabled and has effective-dated values. A new value applies to activities whose contribution time is at or after the new value's start. Rows already recorded never change.
6. Re-scoring history is a deliberate admin action for one automatic kind. The admin sets a past start date and a value (or disables the kind for that window) and reviews a preview: the rows, the members, the point change, and any presence awards that change as a result. After confirmation, the system replaces the affected awards with reversal and award pairs. The action is audited. An admin cannot apply a re-score that changes their own points; another admin with the same access must apply it.

### 3. What earns automatic points

An activity earns automatic points only when someone other than the member confirmed it, in a record the platform already trusts. Event-bound activities count only once the event is **completed**, because a completed event can no longer be cancelled.

| Kind | Counts when | Contribution time |
|---|---|---|
| Event attendance | the member has a check-in at the completed event, from a QR scan, manual code, staff search or offline sync. Staff cannot check themselves in | the check-in's scan time |
| Main speaker talk | the speaker participation is approved, the event is completed, and the speaker is not a no-show. A no-show is defined by the existing tracking rule: the event used door check-in, and the speaker had a ticket and no check-in. Online events, which have no door check-in, need approval and completion only | the event start |
| Co-speaker talk | the co-speaker participation is approved (it exists only while an accepted invitation sits on an approved talk), the event is completed, and the co-speaker is not a no-show (same rule) | the event start |
| Volunteer task | an organizer marked the assignment completed (volunteers cannot complete their own), and the event is completed | the event start |
| Q&A question | the admin who last marked it answered is not its author, it is not anonymous, and the event is completed | when the question was asked |
| Topic proposal | an admin other than the author moved it to "accepted for CFP" or "scheduled" | the first approval after the topic was last reopened. Later moves to "scheduled" or "archived" don't change it. A topic award is not linked to an event |

7. Nothing else earns automatic points: registrations, staff assignments, certificates, badges, feedback, polls, reactions, recaps, resources, referrals and check-in staffing do not.
8. Certificates never add points, because they restate the attendance or the talk already counted. Certificates follow their own rule, so a speaker can hold a certificate without talk points when the door scan was missed. An admin can credit the talk (rule 18).
9. Anonymous questions are never credited, so crediting cannot reveal who asked them.
10. Organizer duty has no completion record in the platform, so an admin awards it, in bulk per event, with a preview.

### 4. Combining roles in one event

11. A member gets at most one presence award per event: main speaker talk (50), co-speaker talk (30) or event attendance (10), whichever is highest. Speaking includes being present, and the same check-in proves both.
12. Volunteer task and organizer duty add to the presence award.
    - Each completed volunteer assignment counts once; the platform allows one per event and person.
    - There is at most one organizer duty per member and event.
    - The bulk organizer preview shows who already has volunteer points, so the admin can decide.
13. Each credited question and each approved topic counts separately.
14. Special contributions and adjustments follow the admin's decision.

### 5. When a source stops counting

15. If a source stops qualifying, the system adds a reversal of the award. Examples: a question is reopened or hidden, or a topic goes back to open. If the source qualifies again, the system adds a new award. History is never deleted.
16. Archiving or merging a topic after approval keeps the award.
17. Deleting an event reverses every automatic award linked to it, including awards an admin credited for a source at that event. Organizer duty, special contributions and adjustments linked to the event stay, and keep the event title. If the reversals cannot be recorded at that moment, the deletion fails and the admin tries again.
18. If an admin reverses an automatic award, the system does not re-create it. An admin can credit a source explicitly, but only when the source meets every rule in section 3 except two:
    - the door scan for talks, for example a remote speaker at a hybrid event;
    - an earlier admin reversal of that source.

    Anonymous or self-confirmed activity, unapproved participations or topics, and events that are not completed cannot be credited.
19. When an admin reverses, replaces or credits a presence award, rule 11 is applied in the same step. Reversing a talk award gives the attendance award back if the member checked in, and crediting a talk replaces an attendance award.
20. A system reversal is always recorded in full, even when it makes the member's total negative. The member then drops off the boards, sees the negative total, and appears in the admins' negative-balance list.
21. A failure to record points never blocks the original action, such as completing an event or moderating a question. The system records the gap durably, and the consistency task repairs it on its next run, whatever the event's age. Event deletion is the exception (rule 17).

### 6. Admin operations

22. Admins can:
    - view any member's total and full history;
    - record a contribution (organizer duty, special contribution);
    - add or deduct points;
    - reverse or replace a row;
    - credit a source;
    - bulk-award organizer duty or a special contribution to selected people of a completed event, after a preview;
    - manage the scoring rules and re-score history;
    - review the operation and audit history.

    In a bulk award, suspended or deactivated accounts receive points too and are flagged in the preview.
23. Access follows least privilege, and no admin has it by default. An operator grants a capability to a named admin with a command-line task and a reason. There are three capabilities:
    - **view**: read everything, including internal reasons and evidence;
    - **manage**: view, plus every point operation;
    - **configure**: view, plus the scoring rules and re-scoring.

    Losing the admin role removes the capabilities. The admin menu shows the contributions area only to admins who hold a capability.
24. Admins cannot record, adjust, reverse, replace or credit rows for themselves. A bulk award skips the acting admin, and a re-score that touches the acting admin's rows is refused for that admin. Points an admin earns from their own verified activities are recorded normally.
25. Every admin operation needs a fresh identity check (step-up) and an internal reason, and is written to the admin audit log. Repeating the same request, for example after a lost response, returns the original result and changes nothing.
26. An admin operation that lowers a member's all-time total is refused if the total would end below zero, counting every row the operation adds. Operations that raise the total are always allowed.

### 7. Evidence

27. Evidence is optional: up to three items per operation, each a file or a reference link.
28. Files go to the existing private storage:
    - PDF, PNG, JPEG or WebP, at most 10 MiB, with content checks;
    - images are re-encoded to at most 1,920 pixels on the longest side, which removes embedded metadata;
    - only admins with a contribution capability can download them;
    - a file that no operation uses within an hour is deleted;
    - the platform records a file before it stores it, and the daily storage check never deletes a stored file it has no record of: it only reports it, so it can be matched after a database restore.
29. Links must be https to a public host. The platform never opens or downloads them.
30. Evidence, internal reasons, who made an adjustment, and audit data are visible only to admins with a contribution capability. This includes the central admin audit log: its contribution entries are listed, and counted, only for admins with a capability. Changes of the runtime switches stay visible to every admin. Public pages and the member's own view show the public description only.

### 8. Who appears publicly

31. A member appears on the leaderboard and has a public contribution page only when all three hold: the account is active, the public profile is on, and the new setting "Show me on the community leaderboard" is on. The setting is off until the member turns it on.
32. Turning the profile private hides the member from the boards at once, but the leaderboard setting keeps its value. Turning the profile back on restores the listing without asking again. The settings page explains this.
33. Turning the setting on makes these public, even for activities hidden on the profile:
    - name and avatar;
    - total, rank and events contributed;
    - the breakdown by kind;
    - the contribution history (event titles, topic titles and activity types).

    Question texts never appear.
34. Members who are not listed keep earning points and can see their own total and history. They are never shown a hypothetical rank. "My ranking" tells them why they are not listed: the profile is private, the setting is off, or they have no points in the period, checked in that order.
35. Suspended or deactivated accounts drop off the boards and keep their history.
36. Titles are the existing badges. The contribution page shows the member's most recently earned badge as their title when the member shows badges on their profile. Points never create levels or tiers.

### 9. Ranking

37. Global rank is the position among publicly eligible members with a total above zero in the selected period.
38. The order is: higher total first; then whoever reached their current total earlier; then the member's internal id. Every member has exactly one rank, so the podium never has two firsts. The same rule serves the podium, the list, "My ranking" and the contribution page.
39. "Reached their current total" means the start of the final stretch during which the member has held at least that total. A reversal counts at the reversed row's time, so a cancelled award never counted. Examples:
    - +60 in January and -10 in March gives 50, reached in January;
    - +10 in January, -10 in February and +10 in March gives 10, reached in March.
40. Periods are all time (the default), a calendar year, or a calendar month, with boundaries in Asia/Ho_Chi_Minh time, counted by contribution time. A reversal counts in the period of the row it cancels and keeps its own recording time for audit.
41. The board does not reorder while someone reads it.
    - When results change, a notice offers a refresh, and the page shows when its data was last updated.
    - With live updates switched on, the notice appears within about 15 seconds of a change, including changes recorded by scheduled jobs such as event completion. It also appears when a member joins or leaves the public boards (opt-in, public profile, suspension or reactivation), whatever their points. With live updates switched off, it appears on the next page load that sees newer data.
    - Pages of one view read the same snapshot, so ranks do not shift between pages. A snapshot stays readable for 30 minutes after newer results arrive. After that, or when a page asks for a snapshot that doesn't exist yet, the next page shows the latest results for the whole board and says so.
    - Nobody can read older states of the board, so a member's past totals can't be compared to find removed points.

### 10. Leaderboard and contribution pages

42. Leaderboard (`/leaderboard`):
    - **Header:** the title "Community Leaderboard", one sentence on what points mean, a period selector, the update time and "How points work".
    - **Podium:** up to three members. On desktop it is 2-1-3, bottom-aligned, with first place 15-20% taller whatever the names. On mobile, first place is full width, with second and third below.
    - **List:** from rank 4, in server-side pages of 25, with the line "Showing ranks 4–28 of 34 ranked members".
    - **My ranking:** for signed-in members.
    - When fewer than three members are ranked, only the real places show. Nobody is invented.
43. Contribution page (`/members/:memberId/contributions`):
    - **Header:** the member profile header, avatar on the left, with the honor ring for the all-time top three, the total, the title (rule 36), and a back link that restores the previous board view.
    - **Overview:** the total, "All-time rank N of M" and events contributed.
    - **Breakdown by kind:** shares over counted positive points, with adjustments listed separately.
    - **Trend:** monthly, over 12 or 24 months.
    - **History:** paginated. Public visitors see the rows that count, which add up to the total, and can't see whether a row replaced an earlier one. The member also sees reversed rows, struck through and labelled.
44. Gold, silver and bronze are a documented design-system exception.
    - They are limited to avatar rings, rank numerals and a small honor mark, with contrast-checked Light and Ink values.
    - No glow, metallic gradients, shimmer, decorative shadows, glass, hover elevation, confetti or gaming effects.
    - Only three motions, all off under reduced motion: a one-time staggered entrance of the podium, a light counter on the three podium totals (the real value is always available to screen readers), and a short page transition between the board and a contribution page.

### 11. Backfill and rollout

45. A backfill credits activities from before launch, by the same rules.
    - It has a dry run with per-kind counts and skip reasons.
    - It works in batches and resumes after an interruption.
    - It never changes source records and uses the real contribution times.
    - It adds nothing when run again.
46. A consistency task runs every 30 minutes in repair mode. It first repairs the gaps recorded under rule 21, then reverses any award still linked to a deleted event, then checks recent events. It can also report on all history without changing anything.
47. The public pages stay off in production until the operator has run the backfill dry run, the backfill and a full consistency check.
    - An admin then turns them on with the "Community leaderboard" switch on the admin settings page. No redeploy or restart is needed.
    - The switch refuses to turn on until a completed backfill and a later full consistency check with no problems exist.
    - The ledger and the admin tools work while the pages are off.
    - `COMMUNITY_LEADERBOARD_ENABLED` only sets the switch's value the first time the application starts with this feature: off in production, on in development and test.

### 12. Runtime switches (addendum of 2026-12-20)

48. Two switches live on the admin settings page, which only admins can open: "Community leaderboard" and "Ink theme". Changing one takes effect on the next request, with no redeploy or restart. Pages already open in a browser pick it up on their next full load.
    - **Ink theme off.** Everyone gets the Light theme and the theme controls disappear. Each visitor's saved choice is kept and comes back when the switch is turned on again. Any admin may change this switch.
    - **Community leaderboard.** Only admins with the configure capability may change it, and each change needs a fresh identity check. Turning it off hides the board and the contribution pages at once.
    - **Audit.** Every change is written to the admin audit log with the old and new value.
49. `INK_THEME_ENABLED` and `COMMUNITY_LEADERBOARD_ENABLED` only set each switch's first value. After that, the setting saved by the admins wins. When the environment says otherwise, the web server logs one warning each time it starts, and nothing else changes.

### 13. Out of scope

- Levels, tiers or rank badges from points.
- Per-event or team boards.
- Rewards.
- Notifications about rank changes.
- A daily activity heatmap.
- In-app management of contribution capabilities.
- Any change to existing activity lifecycles.

## Open questions

None. ADR-057 decides the eight points the owner left open.
