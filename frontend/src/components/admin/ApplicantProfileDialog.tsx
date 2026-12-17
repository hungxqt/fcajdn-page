import { profileLinkForReview, type ProfilePlatform } from '../../lib/profileLinks';
import { ExternalLink } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { FacebookIcon, LinkedInIcon } from '../ui/BrandIcons';
import { Modal } from '../ui/Modal';
import { ApplicantAttendanceBadge } from './ApplicantAttendanceBadge';
import { cloudExperienceLabel, occupationLabel } from './applicantProfileLabels';
import { useSafeAuthUser } from './useSafeAuthUser';
import type { AdminRegistrationApplicantView, AdminRegistrationView } from '../../types/api';

function ProfileRow({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[8.5rem_1fr] items-center gap-4 border-0 border-t border-solid border-border-subtle py-3 first:border-t-0">
      <dt className="m-0 text-sm text-text-muted">{label}</dt>
      <dd className="m-0 min-w-0 text-sm font-medium text-text-strong">{children}</dd>
    </div>
  );
}

function ProfileLink({ platform, value, invalid: flagged, label, icon }: {
  platform: ProfilePlatform;
  value?: string | null;
  invalid?: boolean;
  label: string;
  icon: ReactNode;
}) {
  const { href, invalid } = profileLinkForReview(platform, value, flagged);
  if (invalid) return <Badge tone="outline">Invalid {label} link</Badge>;
  if (!href) return <span className="font-normal text-text-muted">Not provided</span>;
  return (
    <a
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      aria-label={`Open ${label} profile`}
      style={{ display: 'inline-flex', alignItems: 'center', gap: '0.625rem' }}
      className="max-w-full text-text-strong no-underline hover:underline focus-visible:shadow-focus"
    >
      {icon}
      <span>{label}</span>
      <ExternalLink className="size-4 shrink-0 text-text-muted" aria-hidden="true" />
    </a>
  );
}

/** Applicant name that opens a dialog with the full applicant profile, keeping the review table compact. */
export function ApplicantProfileDialog({ applicant, attendance, compact }: { applicant: AdminRegistrationApplicantView; attendance?: AdminRegistrationView['applicant_attendance']; compact?: boolean }) {
  const [open, setOpen] = useState(false);
  const user = useSafeAuthUser();
  return (
    <>
      <button
        type="button"
        className={`m-0 cursor-pointer appearance-none border-0 bg-transparent p-0 text-left font-semibold text-text-strong underline decoration-dotted underline-offset-4 hover:decoration-solid focus-visible:shadow-focus ${compact ? 'block max-w-full truncate text-sm' : 'text-base'}`}
        aria-haspopup="dialog"
        title={compact ? applicant.name : 'View applicant profile'}
        onClick={(event) => {
          event.stopPropagation();
          setOpen(true);
        }}
      >
        {applicant.name}
      </button>
      <Modal
        open={open}
        title="Applicant profile"
        onClose={() => setOpen(false)}
        footer={(
          <>
            {user?.role === 'admin' ? (
              <Button asChild variant="outline">
                <Link
                  to={`/admin/users/${encodeURIComponent(applicant.id)}`}
                  onClick={(event) => event.stopPropagation()}
                >
                  View user profile
                </Link>
              </Button>
            ) : null}
            <Button type="button" variant="secondary" onClick={() => setOpen(false)}>Close</Button>
          </>
        )}
      >
        <div className="ui-flex ui-flex-col ui-gap-4" onClick={(event) => event.stopPropagation()}>
          <div className="rounded-lg bg-surface-subtle px-4 py-3">
            <div className="text-base font-semibold text-text-strong">{applicant.name}</div>
            <div className="break-all text-sm text-text-muted">{applicant.email}</div>
          </div>
          <dl className="m-0">
            <ProfileRow label="Current status">{occupationLabel(applicant)}</ProfileRow>
            <ProfileRow label="Cloud experience">{cloudExperienceLabel(applicant.cloud_experience_band)}</ProfileRow>
            <ProfileRow label="LinkedIn"><ProfileLink platform="linkedin" value={applicant.linkedin_url} invalid={applicant.invalid_linkedin_url} label="LinkedIn" icon={<LinkedInIcon />} /></ProfileRow>
            <ProfileRow label="Facebook"><ProfileLink platform="facebook" value={applicant.facebook_url} invalid={applicant.invalid_facebook_url} label="Facebook" icon={<FacebookIcon />} /></ProfileRow>
            <ProfileRow label="Attendance"><ApplicantAttendanceBadge compact applicantId={applicant.id} attendance={attendance ?? null} /></ProfileRow>
          </dl>
        </div>
      </Modal>
    </>
  );
}
