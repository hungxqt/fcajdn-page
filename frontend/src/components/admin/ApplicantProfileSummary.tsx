import { profileLinkForReview } from '../../lib/profileLinks';
import { ExternalLink } from 'lucide-react';
import { FacebookIcon, LinkedInIcon } from '../ui/BrandIcons';
import { Badge } from '../ui/Card';
import { cloudExperienceLabel, occupationLabel } from './applicantProfileLabels';
import type { AdminRegistrationApplicantView } from '../../types/api';

type ProfileLinks = Partial<Pick<AdminRegistrationApplicantView,
  'linkedin_url' | 'facebook_url' | 'invalid_linkedin_url' | 'invalid_facebook_url'
>>;

export function ApplicantProfileLinks({ applicant }: { applicant: ProfileLinks }) {
  const links = [
    { label: 'LinkedIn', ...profileLinkForReview('linkedin', applicant.linkedin_url, applicant.invalid_linkedin_url) },
    { label: 'Facebook', ...profileLinkForReview('facebook', applicant.facebook_url, applicant.invalid_facebook_url) },
  ].filter(({ href, invalid }) => href || invalid);
  if (links.length === 0) return <span className="text-xs text-text-muted">No profile links</span>;
  return (
    <span className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
      {links.map(({ label, href }) => href ? (
        <a key={label} href={href} target="_blank" rel="noopener noreferrer" className="ui-inline-flex ui-items-center ui-gap-2 text-sm underline">
          {label === 'LinkedIn' ? <LinkedInIcon className="size-5" /> : <FacebookIcon className="size-5" />}{label}<ExternalLink className="size-ext-16" aria-hidden="true" />
          <span className="sr-only"> (opens in a new tab)</span>
        </a>
      ) : (
        <Badge key={label} tone="outline">Invalid {label} link</Badge>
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
