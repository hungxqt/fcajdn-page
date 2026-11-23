# E-mail rewrite: review drafts

Purpose: review drafts only (no code changed) of every system e-mail, rewritten in clear English in the style of Google's event e-mails. Each file maps 1:1 onto a template folder (`subject.t`, `text.t`, `html.t`) and keeps the existing variables and conditional branches. Items marked `[DECISION]` need the owner's approval; items marked `[NEEDS NEW VARIABLE: name]` need a Rust/data change (collected below).

The standard footer (see style guide, item 6) is written out in each draft. Contact URL is a stand-in, see "Contact channel".

## Style guide
1. Greeting: `Hi {{ recipient_name }},` (auth mails: `Hi {{ name }},`).
2. First line: one sentence saying what happened.
3. Short labelled blocks where useful: About the event / When? / Where? / Your ticket / What happens next?
4. One clear primary link (a button in HTML, a bare URL on its own line in text).
5. `Enjoy the event!` only for confirmed attendance (approved registration, 24 h reminder).
6. Standard footer (text version):
```
Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
7. Dates in the event's timezone, format `Sat, Nov 14, 1:00 PM (GMT+07:00)`; ranges: `Sat, Nov 14, 1:00 PM - 5:00 PM (GMT+07:00)`.
8. Friendly, concise, no emojis, no "dear user" filler. Subjects start with the key word: `New event:`, `Reminder:`, `Updated:`, `Cancelled:`.

## Contact channel
Only a Facebook GROUP exists in the repo: `https://www.facebook.com/groups/1829595901579920` (used in `frontend/src/components/home/HeroVideoSection.tsx` and `frontend/src/components/events/FaqSection.tsx`). No fanpage URL was found anywhere.
**NEEDS CONFIRMATION: fanpage URL.** The drafts use the group URL as a stand-in; replace it with the FCAJ fanpage URL when confirmed. Recommend storing it in one setting (see cross-cutting changes) so it is changed in one place.

## All e-mails

| # | File | Trigger | Recipients | New subject |
|---|------|---------|------------|-------------|
| 01 | `01-welcome.md` | Sign-up, verify address | New user | Verify your e-mail address for FCAJ Da Nang |
| 02 | `02-forgot.md` | Password reset request | Account owner | Reset your FCAJ Da Nang password |
| 03 | `03-ownership.md` | User asks to confirm e-mail ownership | Signed-in user | Confirm you own this e-mail address |
| 04 | `04-email_change_confirm.md` | User asks to change sign-in e-mail | NEW address | Confirm your new e-mail address |
| 05 | `05-email_change_notice.md` | Same request, security notice | CURRENT address | Someone asked to change the e-mail on your FCAJ Da Nang account |
| 06 | `06-event_published.md` | Event published | Users with new-event notifications on | New event: {{ event.title }} |
| 07 | `07-event_reminder_24h.md` | About 24 h before start | Confirmed attendees | Reminder: {{ event.title }} starts tomorrow |
| 08 | `08-event_schedule_changed.md` | Organizer changes time/venue | Registered users | Updated: date or location changed for {{ event.title }} |
| 09 | `09-event_cancelled.md` | Organizer cancels event | Registered users | Cancelled: {{ event.title }} |
| 10 | `10-attendee_application_received.md` | User applies to a curated event | Applicant | We received your registration: {{ event.title }} |
| 11 | `11-attendee_application_reviewed.md` | Admin finalizes list | Applicant | You are in: / Your registration for {{ event.title }} (branch) |
| 12 | `12-attendee_registration_revoked.md` | Admin revokes an approved seat | Attendee | Your seat for {{ event.title }} has been withdrawn |
| 13 | `13-speaker_submission_received.md` | Talk proposal submitted | Proposer | We received your talk proposal: {{ event.title }} |
| 14 | `14-speaker_submission_reviewed.md` | Proposal approved/rejected | Proposer | Your talk is approved: / Update on your talk proposal: (branch) |
| 15 | `15-speaker_submission_revision_requested.md` | Organizer asks for changes | Proposer | Changes requested for your talk proposal: {{ event.title }} |
| 16 | `16-speaker_submission_revoked.md` | Organizer withdraws a talk | Speaker | Your speaker slot at {{ event.title }} has been withdrawn |
| 17 | `17-admin_finalize_reminder.md` | Registration closed, pending applications remain | Organizers/admins | Action needed: finalize the attendee list for {{ event_title }} |
| 20 | `20-proposed-attendee-registration-cancelled.md` | PROPOSED: user cancels own registration | That user | You cancelled your registration: {{ event.title }} |
| 21 | `21-proposed-rejection-reason.md` | PROPOSED: optional reason in 11 | Applicant | (no new mail) |

Manual/admin e-mails: `src/services/admin_manual_emails.rs` reuses these same templates (it calls the `EventNotificationMailer::build_*` functions) for admin test sends and prefixes the subject with `[THỬ NGHIỆM]` and a Vietnamese banner in text/html. Rewriting the templates therefore automatically rewrites test sends too. **[DECISION]** translate `TEST_SUBJECT_PREFIX` and the banner to English (`[TEST]`, "This is a test e-mail from the admin area; no data was changed") for consistency. The test at `admin_manual_emails.rs` around the `thu hồi` / `chỉnh sửa` assertions (lines ~1762, 1776) checks Vietnamese subject words and must be updated.

## Cross-cutting code changes
1. **Date/time format (Rust).** `format_starts_at_local` in `src/mailers/event_notifications.rs` returns `dd/mm/YYYY HH:MM <IANA zone>` (e.g. `14/12/2026 19:00 Asia/Ho_Chi_Minh`). Change to chrono `"%a, %b %-d, %-I:%M %p"` followed by ` (GMT%:z)` on the same zoned datetime, giving `Sat, Nov 14, 1:00 PM (GMT+07:00)`. Notes: `%-d`/`%-I` (no zero pad) work on chrono; `%:z` gives `+07:00`. Add the year when it differs from the current year (`%a, %b %-d, %Y, ...`) **[DECISION]**. Optional helper `format_range_local(start, end, tz)` for `1:00 PM - 5:00 PM`. Also used for `materials_closes_at_local` (speaker reviewed). Existing test `starts_at_is_formatted_in_the_event_timezone` must be updated.
2. **English labels.** `location_label()` returns Vietnamese; change to `In person` / `Online` / `Hybrid (in person and online)`. `status_label()` in `src/models/email_notifications.rs` (two enums) is Vietnamese and is not used by the new drafts; remove the inserts.
3. **Base URL.** Mailers already read `settings.frontend_url` (env/config `FRONTEND_URL`) and trim the trailing slash. No new variable; keep using it. Add one setting for the contact URL (e.g. `settings.mail.contact_url`) and insert it as `contact_url` into every context (auth and event) instead of hardcoding in 17 templates. Until then the footer URL is literal.
4. **Links to My events.** `registration_url` and `participations_url` are `{frontend}/me/participations`. After the My events UX plan lands, change to `{frontend}/me/events/{eventId}` (needs `event_pid` in the mail inputs for 10, 11, 12; already present for 07, 08).
5. **Text + HTML parity.** Every draft is the text version; `html.t` must carry the same blocks and wording. Auth `html.t` files are unstyled; reuse the styled layout of `attendee_application_received/html.t`. Keep `| escape_html` on all user values in HTML only; set `<html lang="en">`. Tests already assert escaping.
6. **Unsubscribe/preferences.** Exists only in `event_published` (`preferences_url`, `unsubscribe_url`); kept there only. Transactional mails carry none today and the drafts add none.
7. **Footer line "Please do not reply".** Present today in 10 and 11 only; draft keeps it in 10 (see decision there). Decide whether to use one consistent line everywhere.
8. **Subject with branch.** 11 and 14 use `{% if approved %}` in `subject.t` (today no branches in subjects).

## New variables (collected)
| Variable | Needed by | Source |
|----------|-----------|--------|
| `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`, `event.venue_address` | 10, 11 (approved) | Event is loaded already; pass into the input struct like in `build_event_reminder_24h` |
| `event.ends_at_local` | 06 (optional), 09 (no) | Event |
| `event_pid` / `/me/events/{eventId}` in `registration_url` | 10, 11, 12 | Mail input |
| `ticket_url` (optional alias of the new My events link) | 07 | URL builder |
| `revoke_reason` | 12 (optional) | New attendee-facing admin field |
| `revoke_note` | 16 (optional) | Existing note, if owner agrees to mail it |
| `rejection_reason` | 11 via 21 (optional) | New attendee-facing field |
| `cancellation_reason` | 09 (optional) | Existing; deliberately not mailed today |
| `previous_starts_at_local`, `previous_venue_name` | 08 (optional) | Event change history |
| `new_email_masked` | 05 (optional) | Pending e-mail change |
| `revision_deadline_local` | 15 (optional) | Only if a revision deadline exists |
| `contact_url` | all | New mail setting |

## Open owner decisions (summary)
- Fanpage URL (page, not group): needs confirmation.
- Greeting by name in auth mails (`name` is already in the context).
- Branched vs neutral subjects for 11 and 14; "starts tomorrow" wording in 07; "open for registration" in 06.
- Whether to mail reasons (12, 16, 11 via 21, 09).
- Truth checks on promises written into the drafts: ticket is a QR shown at check-in; cancelled event invalidates registrations; schedule change keeps registrations; speakers get their own ticket; reset link single use; backup choice name in 13.
- Keep `[EventHub]` prefix in 17; include contact line in the admin mail.
- Year in dates; English test banner for admin test sends.
- Send the NEW cancel-confirmation mail (20).

## Implementation steps
1. Confirm decisions above and the fanpage URL.
2. Rust: new date formatter, English `location_label`, remove `status_label` inserts, add `contact_url`, extend inputs for the missing variables (table above).
3. Edit the 17 template folders (`subject.t`, `text.t`, `html.t`) to match the approved drafts; keep `escape_html` in HTML.
4. Update render tests in `src/mailers/auth.rs` and `src/mailers/event_notifications.rs` (and the Vietnamese-word assertions in `src/services/admin_manual_emails.rs`): English subjects, new date format, no `online_url`, escaping, subject newline stripping, both branches of 11 and 14.
5. Switch URLs to `/me/events/{eventId}` once the UX plan lands.
6. No DB migration is needed for rewriting existing mails. A migration is needed only if the new mail 20 is accepted (see below).

## Proposed new e-mails
- `20-proposed-attendee-registration-cancelled.md`: confirmation when a user cancels their own registration. NEW type: requires a migration updating `ck_outbox_events_type` and `ck_email_notifications_type`, new model enum value, builder, template folder, enqueue call and tests.
- `21-proposed-rejection-reason.md`: optional reason in the rejection mail; no new type, but a new field. Recommendation there: do not mail a reason by default.
