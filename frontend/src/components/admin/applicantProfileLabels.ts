import type { AdminRegistrationApplicantView, CloudExperienceBand } from '../../types/api';

const EXPERIENCE_LABELS: Record<CloudExperienceBand, string> = {
  lt_1: 'Less than 1 year of cloud experience',
  '1_3': '1–3 years of cloud experience',
  '3_5': '3–5 years of cloud experience',
  gt_5: 'More than 5 years of cloud experience',
};

export function cloudExperienceLabel(band: string | null | undefined): string {
  return (band && band in EXPERIENCE_LABELS ? EXPERIENCE_LABELS[band as CloudExperienceBand] : undefined) ?? 'Cloud experience not provided';
}

export function occupationLabel(applicant: AdminRegistrationApplicantView): string {
  if (applicant.occupation_status === 'student') {
    return applicant.school_name ? `Student at ${applicant.school_name}` : 'Student';
  }
  if (applicant.occupation_status === 'working') {
    const parts = [applicant.job_title, applicant.company_name].filter(Boolean);
    return parts.length > 0 ? `Working: ${parts.join(' at ')}` : 'Working professional';
  }
  return 'Occupation not provided';
}
