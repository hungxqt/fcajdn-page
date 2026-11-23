# E-mail rewrite: review drafts

Purpose: review drafts only (no code changed) of every system e-mail, rewritten in clear English in the style of Google's event e-mails. Each file maps 1:1 onto a template folder (`subject.t`, `text.t`, `html.t`) and keeps the existing variables and conditional branches. All open decisions have been taken with proposed defaults (see "Decisions taken (please review)"). Items marked `[NEEDS NEW VARIABLE: name]` need a Rust/data change (collected below).

The standard footer (see style guide, item 6) is written out in each draft. The contact URL comes from one setting, see "Contact channel".

## Style guide
1. Greeting: `Hi {{ recipient_name }},` (auth mails: `Hi {{ name }},`; the admin mail 17 also uses `recipient_name`).
2. First line: one sentence saying what happened.
3. Short labelled blocks where useful: About the event / When? / Where? / Your ticket / What happens next?
4. One clear primary link (a button in HTML, a bare URL on its own line in text).
5. `Enjoy the event!` only for confirmed attendance (approved registration, 24 h reminder). The standard footer is omitted only in the internal admin mail 17.
6. Standard footer (text version):
```
Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
7. Dates in the event's timezone, format `Sat, Nov 14, 1:00 PM (GMT+07:00)`; ranges: `Sat, Nov 14, 1:00 PM - 5:00 PM (GMT+07:00)`.
8. Friendly, concise, no emojis, no "dear user" filler. Short sentences. Subjects start with the key word: `New event:`, `Reminder:`, `Updated:`, `Cancelled:`. Mails with an outcome (11, 14) use a neutral subject.

## Contact channel
The contact channel is the existing FCAJ Facebook GROUP: `https://www.facebook.com/groups/1829595901579920` (also used in `frontend/src/components/home/HeroVideoSection.tsx` and `frontend/src/components/events/FaqSection.tsx`). Every draft uses `{{ contact_url }}` and the line "Questions? Contact us on the FCAJ Facebook community: <url>". `contact_url` is one configurable setting (e.g. `settings.mail.contact_url`) defaulting to the group URL above, so it can be changed in one place. Rust change, see cross-cutting changes.

## All e-mails

| # | File | Trigger | Recipients | New subject |
|---|------|---------|------------|-------------|
| 01 | `01-welcome.md` | Sign-up, verify address | New user | Verify your e-mail address for FCAJ Da Nang |
| 02 | `02-forgot.md` | Password reset request | Account owner | Reset your FCAJ Da Nang password |
| 03 | `03-ownership.md` | User asks to confirm e-mail ownership | Signed-in user | Confirm you own this e-mail address |
| 04 | `04-email_change_confirm.md` | User asks to change sign-in e-mail | NEW address | Confirm your new e-mail address |
| 05 | `05-email_change_notice.md` | Same request, security notice | CURRENT address | Someone asked to change the e-mail on your FCAJ Da Nang account |
| 06 | `06-event_published.md` | Event published | Users with new-event notifications on | New event: {{ event.title }} |
| 07 | `07-event_reminder_24h.md` | About 24 h before start | Confirmed attendees | Reminder: {{ event.title }} |
| 08 | `08-event_schedule_changed.md` | Organizer changes time/venue | Registered users | Updated: date or location changed for {{ event.title }} |
| 09 | `09-event_cancelled.md` | Organizer cancels event | Registered users | Cancelled: {{ event.title }} |
| 10 | `10-attendee_application_received.md` | User applies to a curated event | Applicant | We received your registration: {{ event.title }} |
| 11 | `11-attendee_application_reviewed.md` | Admin finalizes list | Applicant | Your registration result: {{ event.title }} |
| 12 | `12-attendee_registration_revoked.md` | Admin revokes an approved seat | Attendee | Your seat for {{ event.title }} has been withdrawn |
| 13 | `13-speaker_submission_received.md` | Talk proposal submitted | Proposer | We received your talk proposal: {{ event.title }} |
| 14 | `14-speaker_submission_reviewed.md` | Proposal approved/rejected | Proposer | Your talk proposal result: {{ event.title }} |
| 15 | `15-speaker_submission_revision_requested.md` | Organizer asks for changes | Proposer | Changes requested for your talk proposal: {{ event.title }} |
| 16 | `16-speaker_submission_revoked.md` | Organizer withdraws a talk | Speaker | Your speaker slot at {{ event.title }} has been withdrawn |
| 17 | `17-admin_finalize_reminder.md` | Registration closed, pending applications remain | Organizers/admins | Action needed: finalize the attendee list for {{ event_title }} |
| 20 | `20-proposed-attendee-registration-cancelled.md` | PROPOSED: user cancels own approved registration | That user | You cancelled your registration: {{ event.title }} |
| 21 | `21-proposed-rejection-reason.md` | DECIDED: no reason in 11 | Applicant | (no new mail) |

Manual/admin e-mails: `src/services/admin_manual_emails.rs` reuses these same templates (it calls the `EventNotificationMailer::build_*` functions) for admin test sends and prefixes the subject with `[THỬ NGHIỆM]` and a Vietnamese banner in text/html. Rewriting the templates therefore automatically rewrites test sends too. Decision: translate `TEST_SUBJECT_PREFIX` and the banner to English (`[TEST]`, "This is a test e-mail from the admin area; no data was changed") for consistency. The test at `admin_manual_emails.rs` around the `thu hồi` / `chỉnh sửa` assertions (lines ~1762, 1776) checks Vietnamese subject words and must be updated.

## Cross-cutting code changes
1. **Date/time format (Rust).** `format_starts_at_local` in `src/mailers/event_notifications.rs` returns `dd/mm/YYYY HH:MM <IANA zone>` (e.g. `14/12/2026 19:00 Asia/Ho_Chi_Minh`). Change to chrono `"%a, %b %-d, %-I:%M %p"` followed by ` (GMT%:z)` on the same zoned datetime, giving `Sat, Nov 14, 1:00 PM (GMT+07:00)`. Notes: `%-d`/`%-I` (no zero pad) work on chrono; `%:z` gives `+07:00`. Add the year only when it differs from the current year (`%a, %b %-d, %Y, ...`). Optional helper `format_range_local(start, end, tz)` for `1:00 PM - 5:00 PM`. Also used for `materials_closes_at_local` (speaker reviewed). Existing test `starts_at_is_formatted_in_the_event_timezone` must be updated.
2. **English labels.** `location_label()` returns Vietnamese; change to `In person` / `Online` / `Hybrid (in person and online)`. `status_label()` in `src/models/email_notifications.rs` (two enums) is Vietnamese and is not used by the new drafts; remove the inserts.
3. **Base URL.** Mailers already read `settings.frontend_url` (env/config `FRONTEND_URL`) and trim the trailing slash. No new variable; keep using it. Add one setting for the contact URL (e.g. `settings.mail.contact_url`, default `https://www.facebook.com/groups/1829595901579920`) and insert it as `contact_url` into every context (auth and event, except 17) instead of hardcoding it in the templates.
4. **Links to My events.** `registration_url` and `participations_url` are `{frontend}/me/participations`. Change `registration_url` to `{frontend}/me/events/{eventId}` and add `ticket_url` = `{frontend}/me/events/{eventId}#ticket` (needs `event_pid` in the mail inputs for 10, 11, 12; already present for 07, 08).
5. **Text + HTML parity.** Every draft is the text version; `html.t` must carry the same blocks and wording. Auth `html.t` files are unstyled; reuse the styled layout of `attendee_application_received/html.t`. Keep `| escape_html` on all user values in HTML only; set `<html lang="en">`. Tests already assert escaping.
6. **Unsubscribe/preferences.** Exists only in `event_published` (`preferences_url`, `unsubscribe_url`); kept there only. Transactional mails carry none today and the drafts add none.
7. **Footer line "Please do not reply".** Present today in 10 and 11 only and kept there (see decision 10 in the table).
8. **Subjects.** 11 and 14 use a neutral subject, so no branch is needed in `subject.t`.

## New variables (collected)
| Variable | Needed by | Source |
|----------|-----------|--------|
| `contact_url` | all except 17 | New mail setting, default = Facebook group URL |
| `event.starts_at_local`, `event.location_label`, `event.venue_name` | 10 | Event is loaded already; pass into the input struct like in `build_event_reminder_24h` |
| `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`, `event.venue_address` | 11 (approved) | Same |
| `event.ends_at_local` | 06 (optional; start time only if absent) | Event |
| `event_pid` / `/me/events/{eventId}` in `registration_url` | 10, 11 (rejected), 12 | Mail input |
| `ticket_url` (= `/me/events/{eventId}#ticket`) | 07, 08, 11 (approved) | URL builder |
| `revoke_note` | 12, 16 (shown only when entered) | Existing admin note, now mailed; admin dialog should say so |
| `previous_starts_at_local`, `previous_venue_name` | 08 (shown only when known) | Event change history |
| `new_email_masked` | 05 (optional, NOT in the first release) | Pending e-mail change |

Dropped from earlier drafts: `revoke_reason` (replaced by `revoke_note`), `rejection_reason` (decision 17), `cancellation_reason` (decision 11), `revision_deadline_local` (decision 22).

## Decisions taken (please review)
| # | E-mail | Decision | Alternative the owner could pick | Why |
|---|--------|----------|----------------------------------|-----|
| 1 | 01, 02, 04 | Greet by name (`Hi {{ name }},`) | Plain "Hi," | `name` is already in the context; a name reads friendlier and costs nothing |
| 2 | 02 | Drop "and can be used once" | Keep it after verifying the backend marks the token used | Not verified, so the draft makes no promise it may not keep |
| 3 | 05 | Do not show the new address (not even masked) | Show a masked address (needs `new_email_masked`) | Avoids Rust work; the notice already tells the user what to do |
| 4 | 06 | "has been announced", not "open for registration" | Branch on registration state | True at any publish time; no extra variable |
| 5 | 06 | `location_label` becomes English (`In person` / `Online` / `Hybrid (in person and online)`) | Keep Vietnamese labels | The mails are in English; Rust change |
| 6 | 07 | Neutral subject `Reminder: {{ event.title }}`, no "tomorrow" | `... starts tomorrow` | Stays true if the send time drifts |
| 7 | 07 | Neutral wording for attendees and approved speakers; no `online_url` in the mail | Different sentence per role | Role is not in the mail context today; join link stays on the event page (hard rule) |
| 8 | 08 | Shows new and previous time/venue when known ("Was: ..."); says registration and ticket stay valid | Show new details only | Matches Google style; needs `previous_*` variables, degrades gracefully. Backend check: schedule changes must not drop registrations |
| 9 | 09 | Tickets are void, no action needed | Add a next-step link only | Short and clear. Backend check: cancelling an event must cancel registrations |
| 10 | 10, 11 | Keep "Please do not reply" in 10 and 11 only | Add to all, or remove | Matches today; contact line points to Facebook |
| 11 | 09 | Cancellation reason not mailed | Mail `cancellation_reason` | Current deliberate behaviour; reasons can be sensitive |
| 12 | 11 | Neutral subject `Your registration result: {{ event.title }}` | Two subjects, `You are in: ...` / `Your registration for ...` (needs a branch in `subject.t`) | No template change; gentler for rejections |
| 13 | 11 | Approved mail has event name, date/time with GMT offset, venue/address, ticket link (`/me/events/{eventId}#ticket`), "bring your QR ticket", early-cancel line | Shorter mail with only a link | The attendee has everything in the inbox; needs the new event variables |
| 14 | 11 | Reminder sentence says "We usually send a reminder about 24 hours before" | State it as a promise | Only true when reminders are on for the event |
| 15 | 11 | Rejection: "Seats are limited", nothing more | "We had more applications than places" | The shorter line is true for every rejection |
| 16 | 12, 16 | Admin note mailed only when one was entered (`revoke_note`); admin dialog should warn that it is e-mailed | Separate attendee-facing field, or never mail the note | Explains the withdrawal and cuts confused replies; the warning keeps admins careful |
| 17 | 11 / 21 | No reason in the rejection mail | Optional attendee-facing note (`rejection_reason`) | Rejections are capacity-based; reasons invite disputes |
| 18 | 13 | Remove the "backup choice" mention | Re-add under the UI's own name | No matching label exists in the frontend |
| 19 | 14 | Neutral subject `Your talk proposal result: {{ event.title }}` | Two subjects (needs a branch) | Same as 12 |
| 20 | 14 | Say the attendee registration was cancelled and no attendee registration is needed; no promise of a separate ticket | Promise a speaker QR ticket | Not verified that speakers get one |
| 21 | 14 | "We would love to see you propose again" stays for all rejections | Only when feedback is given | Polite and harmless |
| 22 | 15 | No deadline in the mail ("Submit it for review again") | `revision_deadline_local` | No revision deadline exists |
| 23 | 17 | Drop the `[EventHub]` prefix | Keep it for filters | Brand is FCAJ; subject text is still filterable |
| 24 | 17 | No contact line in the admin mail | Add the standard footer | Recipients are the organizers |
| 25 | 17 | Correct singular/plural ("1 application is ...") | Keep "application(s)" | Small template change, reads naturally |
| 26 | 20 | Send the cancel-confirmation mail | Do not send | Confirms the action, protects against accidental cancels; needs a migration and Rust work (new e-mail type) |
| 27 | 20 | Sent only when an approved registration is cancelled, not for withdrawing a pending application | Short "You withdrew your application" mail for pending | Nothing to release for pending; fewer mails |
| 28 | 20 | "If registration is still open, you can apply again" | Remove the sentence | Conditional wording is safe; backend check: re-registration must be allowed |
| 29 | README | Translate the admin test-send banner and prefix to English (`[TEST]`) | Keep Vietnamese | Consistent with the rewritten mails |
| 30 | README | Add the year to dates only when it differs from the current year | Always or never show the year | Short dates for the common case |
| 31 | all | Contact line is "Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}"; one setting, default the Facebook group URL | Hardcode the URL | One place to change |

## Implementation steps
1. Review the "Decisions taken" table above.
2. Rust: new date formatter, English `location_label`, remove `status_label` inserts, add `contact_url`, extend inputs for the missing variables (table above).
3. Edit the 17 template folders (`subject.t`, `text.t`, `html.t`) to match the approved drafts; keep `escape_html` in HTML.
4. Update render tests in `src/mailers/auth.rs` and `src/mailers/event_notifications.rs` (and the Vietnamese-word assertions in `src/services/admin_manual_emails.rs`): English subjects, new date format, no `online_url`, escaping, subject newline stripping, both branches of 11 and 14.
5. Switch URLs to `/me/events/{eventId}` once the UX plan lands.
6. No DB migration is needed for rewriting existing mails. A migration is needed only for the new mail 20 (accepted, see below).

## Proposed new e-mails
- `20-proposed-attendee-registration-cancelled.md`: confirmation when a user cancels their own approved registration (decision 26). NEW type: requires a migration updating `ck_outbox_events_type` and `ck_email_notifications_type`, new model enum value, builder, template folder, enqueue call and tests.
- `21-proposed-rejection-reason.md`: decided not to mail a rejection reason (decision 17); kept as the record of the alternative.
