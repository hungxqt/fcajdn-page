import { ExternalLink } from 'lucide-react';
import { FacebookIcon, LinkedInIcon } from '../ui/BrandIcons';
import { Badge } from '../ui/Card';
import { cloudExperienceLabel, occupationLabel } from './applicantProfileLabels';
import type { AdminRegistrationApplicantView } from '../../types/api';

function safeHttpsUrl(value: string | null | undefined): string | null {
  if (!value || !/^https:\/\/[^/\s]/i.test(value) || /\s/.test(value)) return null;
  try {
    const url = new URL(value);
    return url.protocol === 'https:' && url.hostname ? url.href : null;
  } catch {
    return null;
  }
}

/** Admin-only links to the profiles of the applicant, opened in a new tab without leaking the opener. */
export function ApplicantProfileLinks({ applicant }: { applicant: Pick<AdminRegistrationApplicantView, 'linkedin_url' | 'facebook_url'> }) {
  const links = [
    { label: 'LinkedIn', href: safeHttpsUrl(applicant.linkedin_url) },
    { label: 'Facebook', href: safeHttpsUrl(applicant.facebook_url) },
  ].filter((link): link is { label: string; href: string } => Boolean(link.href));
  if (links.length === 0) return <span className="text-xs text-text-muted">No profile links</span>;
  return (
    <span className="ui-flex ui-flex-wrap ui-gap-3">
      {links.map((link) => (
        <a key={link.label} href={link.href} target="_blank" rel="noopener noreferrer" className="ui-inline-flex ui-items-center ui-gap-2 text-sm underline">
          {link.label === 'LinkedIn' ? <LinkedInIcon className="size-5" /> : <FacebookIcon className="size-5" />}{link.label}<ExternalLink className="size-ext-16" aria-hidden="true" />
          <span className="sr-only"> (opens in a new tab)</span>
        </a>
      ))}
    </span>
  );
}

export function ApplicantProfileSummary({ applicant }: { applicant: AdminRegistrationApplicantView }) {
  return (
    <div className="ui-flex ui-flex-col ui-gap-2">
      <div className="ui-flex ui-flex-wrap ui-gap-2">
        <Badge tone={applicant.occupation_status === 'student' ? 'outline' : 'neutral'}>{occupationLabel(applicant)}</Badge>
        <Badge tone="outline">{cloudExperienceLabel(applicant.cloud_experience_band)}</Badge>
      </div>
      <ApplicantProfileLinks applicant={applicant} />
    </div>
  );
}
