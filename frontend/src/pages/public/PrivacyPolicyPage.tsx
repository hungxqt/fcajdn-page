import { Link } from 'react-router-dom';
import { LEADERBOARD_SETTING_HREF } from '../../components/leaderboard/leaderboardFormat';
import { Card } from '../../components/ui/Card';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

const EFFECTIVE_DATE = 'November 25, 2026';

export function PrivacyPolicyPage() {
  useDocumentTitle('Privacy Policy');

  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-6">
      <header className="flex flex-col gap-2">
        <p className="m-0 text-xs font-medium uppercase tracking-wider text-text-muted">
          FCAJ Da Nang · Community Event Platform
        </p>
        <h1 className="page-title m-0 text-3xl!">Privacy Policy</h1>
        <p className="m-0 text-sm text-text-muted">
          Effective date: <time dateTime="2026-11-25">{EFFECTIVE_DATE}</time>
        </p>
      </header>

      <Card>
        <div className="flex flex-col gap-6 text-sm leading-relaxed text-text-default">
          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">1. Overview &amp; Controller</h2>
            <p className="m-0 text-text-muted">
              This Privacy Policy explains how <strong>FCAJ Da Nang</strong> (AWS First Cloud AI Journey Da Nang)
              collects, uses, stores, and protects information when you browse community events, create an
              account, sign in with email or Google Sign-In, register for events, submit speaker proposals,
              or manage notifications on this website.
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">2. Information We Collect</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                <strong>Account &amp; Profile Details:</strong> Full name, email address, verification and
                email-ownership timestamps, role, account status, profile avatar image (when uploaded), and
                optional applicant/speaker profile details such as occupation band, cloud experience level,
                job title, headline, speaker bio, GitHub/LinkedIn/website URLs.
              </li>
              <li>
                <strong>Authentication Credentials &amp; Security Records:</strong> Argon2id password hashes (only
                when a local password is configured), WebAuthn passkey public keys and metadata, AES-256-GCM
                encrypted TOTP authenticator secrets and hashed single-use recovery codes, server-side
                HttpOnly session hashes, device family summaries derived from User-Agent, and step-up
                re-authentication audit proof records.
              </li>
              <li>
                <strong>Event Participation &amp; Community Activity:</strong> Event registrations, intake answers,
                attendance check-in records, certificates, event feedback, Q&amp;A questions/upvotes,
                topic requests/votes, speaker slide uploads, badges, personal event recaps, and email
                notification opt-in preferences.
              </li>
              <li>
                <strong>Anti-Abuse Rate-Limit Counters:</strong> Client IP addresses (canonicalized for IPv4 or /64
                IPv6 prefixes) and lookup emails are blinded with domain-separated HMAC-SHA256 digests rather
                than stored in plaintext inside HTTP rate-limit buckets.
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">3. Google Sign-In (OAuth 2.0 / OpenID Connect)</h2>
            <p className="m-0 text-text-muted">
              If Google Sign-In is enabled and you choose to authenticate or link your account with Google:
            </p>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                <strong>Minimum Scopes Requested:</strong> We request only <code className="font-mono">openid</code>,{' '}
                <code className="font-mono">email</code>, and <code className="font-mono">profile</code>. We do not
                request offline access, refresh tokens, Gmail contents, Contacts, Drive, Calendar, or other
                Google API scopes.
              </li>
              <li>
                <strong>Data Stored From Google ID Tokens:</strong> We verify Google’s signed ID token
                server-side and retain your canonical issuer (<code className="font-mono">iss</code>), immutable
                Google account subject identifier (<code className="font-mono">sub</code>), email address,
                verified-email flag, display name, and optional Workspace hosted domain (<code className="font-mono">hd</code>).
              </li>
              <li>
                <strong>Zero External Token Storage:</strong> We do not persist Google access tokens, refresh tokens,
                or raw ID tokens, and we never use Google tokens as session credentials. All application sessions
                remain first-party PostgreSQL-backed HttpOnly cookies.
              </li>
              <li>
                <strong>No Automatic Unverified Takeover:</strong> Signing in with Google never silently merges into
                an existing verified password or passkey account without explicit authenticated linking and
                step-up verification inside account settings.
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">4. How We Use Information</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>Authenticate you securely, enforce two-factor/passkey protections, and prevent unauthorized access.</li>
              <li>Process event registrations, speaker evaluations, QR ticket check-ins, and verifiable attendance certificates.</li>
              <li>Deliver strictly transactional verification, security-alert, and opt-in event notification emails.</li>
              <li>Operate platform reliability, spam protection, rate limiting, and administrative auditability.</li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">5. Cookies &amp; Local Storage</h2>
            <p className="m-0 text-text-muted">
              We use strictly necessary first-party, host-only <code className="font-mono">HttpOnly</code>{' '}
              cookies with <code className="font-mono">SameSite=Lax</code> to maintain sessions, bind CSRF
              protections, protect pending Google OAuth and 2FA flows, and track short-lived single-use step-up
              proofs. Authentication credentials and session tokens are never stored in{' '}
              <code className="font-mono">localStorage</code> or <code className="font-mono">sessionStorage</code>.
            </p>
            <p className="m-0 text-text-muted">
              When you add another account on the same browser, we also set a group cookie,{' '}
              <code className="font-mono">__Host-eh_session_group</code> (<code className="font-mono">HttpOnly</code>),
              that holds a random token and no personal data. It points to the list of accounts signed in on that
              browser, which we keep on our servers and delete when you choose &ldquo;Sign out of all accounts on this
              browser&rdquo;. A sign-in security log records the sign-ins and sign-outs of every account, including
              adding, switching and removing accounts on a browser. We keep it for 90 days and store the IP address only
              as a keyed hash, never the address itself.
            </p>
            <p className="m-0 text-text-muted">
              For check-in staff: attendee lists downloaded for offline check-in are deleted from the device when the
              staff session ends. Check-ins recorded offline and not yet synced (the ticket code and scan time, no
              attendee name) stay encrypted on that device and can be used only by the staff account that recorded them,
              until they are synced, deleted by that account, or 24 hours after the event ends.
            </p>
            <p className="m-0 text-text-muted">
              When you arrive at an event link containing first-party campaign or referral query parameters (such as{' '}
              <code className="font-mono">?ref=</code> or <code className="font-mono">?utm_*</code>), we temporarily
              keep those sanitized campaign labels in <code className="font-mono">sessionStorage</code> and a compact
              first-party <code className="font-mono">SameSite=Lax</code> cookie (<code className="font-mono">fcaj_attr</code>,
              7-day maximum age, containing zero personal identifiers) solely so referral attribution survives sign-in
              redirects until you register for the event. No third-party tracking pixels or external analytics tags are used.
            </p>
            <p className="m-0 text-text-muted">
              Your theme choice (System, Light or Ink) is kept in this browser&apos;s{' '}
              <code className="font-mono">localStorage</code> under <code className="font-mono">fcaj:theme</code>. It holds
              no personal data and is never sent to our servers.
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">6. Sharing, Retention &amp; Your Controls</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                <strong>No Sale of Personal Data:</strong> We never sell or rent personal data. Public pages display
                only public event schedules and explicitly opted-in/approved speaker profiles.
              </li>
              <li>
                <strong>Opt-In Attendee Networking Directory:</strong> Event networking directory visibility is
                disabled by default for each event (<code className="font-mono">opted_in = false</code>). Only
                confirmed participants who explicitly opt in appear in an event’s directory, which never exposes
                email addresses, Facebook links, or personal notes outside that event. Members can adjust shared
                links or withdraw visibility immediately at any time.
              </li>
              <li>
                <strong>Opt-In Community Membership Profile:</strong> Public member profiles (
                <code className="font-mono">/members/:memberId</code>) are disabled by default (
                <code className="font-mono">public_profile_enabled = false</code>) and allow granular
                per-section visibility controls. Profiles never expose email addresses, Facebook links, school
                names, or personal event recaps.
              </li>
              <li>
                <strong>Self-Service Export &amp; Unlinking:</strong> Signed-in members can export a complete
                machine-readable JSON copy of their personal data, unlink Google Sign-In, manage passkeys,
                configure a password, or change email preferences from{' '}
                <Link to="/settings/notifications" className="text-primary underline">
                  Account Settings
                </Link>
                .
              </li>
              <li>
                <strong>Account Closure:</strong> You may permanently deactivate your account from{' '}
                <Link to="/settings/notifications#deactivate-account" className="text-primary underline">
                  Account Settings
                </Link>
                . Deactivation immediately revokes all sessions, passkeys, 2FA secrets, OAuth links, calendar
                feeds, active upcoming participations, and uploaded avatars while preserving required community
                audit integrity and certificate verification records as described in our{' '}
                <Link to="/terms" className="text-primary underline">
                  Terms of Service
                </Link>
                .
              </li>
              <li>
                <strong>Unsubscribe:</strong> Every event announcement email includes a one-click{' '}
                <Link to="/unsubscribe" className="text-primary underline">
                  unsubscribe link
                </Link>
                .
              </li>
              <li>
                <strong>Personalized Event Recommendations:</strong> Recommendation shelves are
                computed strictly from your first-party interests, series or topic follows, Topic
                Bank votes, attendance history, and speaker profile with zero third-party tracking or
                clickstream sharing. You may disable personalization at any time in{' '}
                <Link to="/me/profile#personalization" className="text-primary underline">
                  Profile settings
                </Link>
                .
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">7. Security Measures</h2>
            <p className="m-0 text-text-muted">
              All external connections are expected to run over TLS in production, sensitive secrets are encrypted
              at rest, database state changes follow atomic locking and least-privilege database roles, and strict
              Content Security Policy headers disallow third-party tracking scripts.
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">8. Contact &amp; Updates</h2>
            <p className="m-0 text-text-muted">
              For privacy questions, data-access inquiries, or security concerns regarding FCAJ Da Nang community
              operations, contact the event organizers through our official community channels listed on the{' '}
              <Link to="/events" className="text-primary underline">
                Events portal
              </Link>
              . We may update this policy as security controls or community services evolve and will revise the
              effective date above when changes take effect.
            </p>
          </section>

          <section className="flex flex-col gap-2" aria-labelledby="privacy-community-leaderboard">
            <h2 id="privacy-community-leaderboard" className="section-title m-0">
              9. Community leaderboard
            </h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                <strong>Contribution records:</strong> The platform keeps a points record of community
                contributions for every member, such as checked-in attendance, approved Q&amp;A questions,
                approved topic proposals, talks, completed volunteer tasks and organizer duties.
              </li>
              <li>
                <strong>Public listing is opt-in:</strong> You appear on the public leaderboard and your
                contribution page only when your community profile is public and you turn on &ldquo;Show me
                on the community leaderboard&rdquo;. Then your name, avatar, total points, rank, number of
                events contributed, points breakdown and contribution history (event titles, topic titles
                and activity types) become public, even if you hide attendance or speaking history on your
                profile.
              </li>
              <li>
                <strong>Anonymous questions:</strong> Questions asked anonymously in live Q&amp;A never earn
                points, and the text of a question is never shown on the leaderboard.
              </li>
              <li>
                <strong>Admin access:</strong> Admins who hold a contribution role can see the internal
                reasons and evidence recorded with manual awards and corrections. Everyone else sees only the
                public description.
              </li>
              <li>
                <strong>Leaving the leaderboard:</strong> Turning off the leaderboard setting or making your
                profile private removes you from the leaderboard and contribution pages at once. Your points
                stay in the record, and your leaderboard choice is kept, so making your profile public again
                lists you again. Change it in{' '}
                <Link to={LEADERBOARD_SETTING_HREF} className="text-primary underline">
                  Profile settings
                </Link>
                .
              </li>
            </ul>
          </section>
        </div>
      </Card>
    </div>
  );
}
