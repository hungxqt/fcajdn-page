import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

const EFFECTIVE_DATE = 'November 25, 2026';

export function TermsOfServicePage() {
  useDocumentTitle('Terms of Service');

  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-6">
      <header className="flex flex-col gap-2">
        <p className="m-0 text-xs font-medium uppercase tracking-wider text-text-muted">
          FCAJ Da Nang · Community Event Platform
        </p>
        <h1 className="page-title m-0 text-3xl!">Terms of Service</h1>
        <p className="m-0 text-sm text-text-muted">
          Effective date: <time dateTime="2026-11-25">{EFFECTIVE_DATE}</time>
        </p>
      </header>

      <Card>
        <div className="flex flex-col gap-6 text-sm leading-relaxed text-text-default">
          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">1. Acceptance of Terms</h2>
            <p className="m-0 text-text-muted">
              By accessing or using the <strong>FCAJ Da Nang</strong> community event platform (including registering
              an account, signing in via email/password, passkey, or Google Sign-In, RSVP’ing for events, or
              submitting speaker proposals), you agree to comply with these Terms of Service and our{' '}
              <Link to="/privacy" className="text-primary underline">
                Privacy Policy
              </Link>
              .
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">2. Accounts &amp; Authentication Responsibilities</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                You must provide accurate information and sign up only with an email address or federated Google
                identity that you are authorized to use.
              </li>
              <li>
                You are responsible for safeguarding your login credentials, passkeys, authenticator devices, and
                recovery codes, and for promptly reviewing suspicious sessions or security alerts.
              </li>
              <li>
                You may not create automated bulk accounts, bypass rate limits, probe private resources, or
                attempt unauthorized account linking or takeover.
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">3. Event Registrations, Tickets &amp; Attendance</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                Event registrations are subject to organizer review, venue capacity limits, and registration windows.
                Approved tickets are personal and non-transferable unless organizers explicitly allow otherwise.
              </li>
              <li>
                If you cannot attend a confirmed event, cancel promptly so community seats can be offered to
                waitlisted or pending applicants.
              </li>
              <li>
                Attendance certificates are issued based on verified organizer check-in records and remain
                publicly verifiable by certificate code where applicable.
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">4. Speaker Proposals &amp; Community Content</h2>
            <ul className="m-0 flex list-disc flex-col gap-1.5 pl-6 text-text-muted">
              <li>
                Speakers remain the owners of their original presentation slides, code samples, and talk materials.
                By uploading presentation materials and opting in to material sharing, you grant FCAJ Da Nang a
                non-exclusive, royalty-free community license to host and share those materials for attendees.
              </li>
              <li>
                Uploaded files, links, Q&amp;A questions, and topic suggestions must not contain malware, illegal
                content, confidential third-party materials shared without authorization, or harassment.
              </li>
            </ul>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">5. Community Code of Conduct &amp; Acceptable Use</h2>
            <p className="m-0 text-text-muted">
              FCAJ Da Nang is dedicated to a respectful, harassment-free learning environment for everyone
              regardless of background or experience level. Harassment, impersonation, disruption of sessions or
              live Q&amp;A, scraping private endpoints, or attempting to circumvent technical security controls may
              result in registration revocation, content removal, or account suspension.
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">6. Third-Party Services (Google Sign-In)</h2>
            <p className="m-0 text-text-muted">
              Where offered, Google Sign-In allows authentication using your Google Account under OpenID Connect.
              Your relationship with Google remains governed by Google’s own terms and privacy policies. You may
              unlink your Google Account from FCAJ Da Nang at any time inside Account Settings provided you have
              another active sign-in method (such as a passkey or local password) configured.
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">7. Suspension, Deactivation &amp; Availability</h2>
            <p className="m-0 text-text-muted">
              The platform is operated on a community best-effort basis and provided &ldquo;as is&rdquo; without
              warranties of uninterrupted uptime. Organizers reserve the right to modify or reschedule events and
              to suspend or terminate accounts that violate these Terms or pose security risks. Members may
              self-deactivate their accounts at any time via{' '}
              <Link to="/settings/notifications#deactivate-account" className="text-primary underline">
                Account Settings
              </Link>
              .
            </p>
          </section>

          <section className="flex flex-col gap-2">
            <h2 className="section-title m-0">8. Changes to These Terms</h2>
            <p className="m-0 text-text-muted">
              We may revise these Terms of Service to reflect new platform capabilities or legal and security
              requirements. Continued use of the website after revised terms are published constitutes acceptance
              of the updated terms.
            </p>
          </section>
        </div>
      </Card>
    </div>
  );
}
