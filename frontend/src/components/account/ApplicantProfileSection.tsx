import { useEffect, useMemo, useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { FacebookIcon, LinkedInIcon } from '../ui/BrandIcons';
import { Card } from '../ui/Card';
import { SelectField, TextInput } from '../ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import type { CloudExperienceBand, OccupationStatus, ProfileUpdatePayload, UserView } from '../../types/api';

// Inline style: the shared label has no flex layout, so spacing utilities do not reach the icon.
const BRAND_LABEL_STYLE = { display: 'inline-flex', alignItems: 'center', gap: '0.75rem' } as const;

type ProfileForm = {
  occupation_status: OccupationStatus | '';
  school_name: string;
  cloud_experience_band: CloudExperienceBand | '';
  job_title: string;
  company_name: string;
  linkedin_url: string;
  facebook_url: string;
};

function asOccupationStatus(v: string | null | undefined): OccupationStatus | '' {
  return v === 'student' || v === 'working' ? v : '';
}

function asCloudExperienceBand(v: string | null | undefined): CloudExperienceBand | '' {
  return v === 'lt_1' || v === '1_3' || v === '3_5' || v === 'gt_5' ? v : '';
}

const initialProfile = (user: UserView): ProfileForm => ({
  occupation_status: asOccupationStatus(user.profile?.occupation_status),
  school_name: user.profile?.school_name ?? '',
  cloud_experience_band: asCloudExperienceBand(user.profile?.cloud_experience_band),
  job_title: user.profile?.job_title ?? '',
  company_name: user.profile?.company_name ?? '',
  linkedin_url: user.profile?.linkedin_url ?? '',
  facebook_url: user.profile?.facebook_url ?? '',
});

function validate(values: ProfileForm): Record<string, string> {
  const errors: Record<string, string> = {};
  if (!values.occupation_status) errors.occupation_status = 'Choose your current status.';
  if (!values.cloud_experience_band) errors.cloud_experience_band = 'Choose your cloud experience.';
  if (values.occupation_status === 'student' && !values.school_name.trim()) errors.school_name = 'Enter your school.';
  if (values.occupation_status === 'working' && !values.job_title.trim()) errors.job_title = 'Enter your job title.';
  for (const key of ['linkedin_url', 'facebook_url'] as const) {
    const value = values[key].trim();
    if (!value) errors[key] = 'Enter a profile link.';
    else if (value.length > 512 || !/^https:\/\/[^\s/?#][^\s]*$/i.test(value)) errors[key] = 'Enter a valid HTTPS link (up to 512 characters).';
  }
  for (const key of ['school_name', 'job_title', 'company_name'] as const) {
    if (values[key].trim().length > 200) errors[key] = 'Use no more than 200 characters.';
  }
  return errors;
}

export function ApplicantProfileSection({
  incomplete,
  next,
  onDirtyChange,
}: {
  incomplete: boolean;
  next: string | null;
  onDirtyChange?: (dirty: boolean) => void;
}) {
  const { user, setUserDirectly } = useAuth();
  const navigate = useNavigate();
  const baseline = useMemo(
    () =>
      user
        ? initialProfile(user)
        : {
            occupation_status: '' as const,
            school_name: '',
            cloud_experience_band: '' as const,
            job_title: '',
            company_name: '',
            linkedin_url: '',
            facebook_url: '',
          },
    [user],
  );
  const [values, setValues] = useState<ProfileForm>(baseline);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const dirty = Boolean(user && JSON.stringify(values) !== JSON.stringify(baseline));

  useEffect(() => {
    onDirtyChange?.(dirty);
    return () => onDirtyChange?.(false);
  }, [dirty, onDirtyChange]);

  if (!user) return null;

  const update = <K extends keyof ProfileForm>(key: K, value: ProfileForm[K]) => {
    setValues((current) => ({ ...current, [key]: value }));
    setSaved(false);
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const nextErrors = validate(values);
    setErrors(nextErrors);
    setFormError(null);
    setSaved(false);
    if (Object.keys(nextErrors).length) return;
    const student = values.occupation_status === 'student';
    const payload: ProfileUpdatePayload = {
      occupation_status: values.occupation_status || null,
      school_name: student ? values.school_name.trim() : '',
      cloud_experience_band: values.cloud_experience_band || null,
      job_title: student ? '' : values.job_title.trim(),
      company_name: student ? '' : values.company_name.trim(),
      linkedin_url: values.linkedin_url.trim(),
      facebook_url: values.facebook_url.trim(),
    };
    setSaving(true);
    try {
      const updated = await apiFetch<UserView>('/api/v1/me', { method: 'PATCH', body: payload });
      setUserDirectly(updated);
      if (next?.startsWith('/') && !next.startsWith('//') && !next.includes('\\')) navigate(next, { replace: true });
      else setSaved(true);
    } catch (error) {
      setErrors(extractFieldErrors(error));
      setFormError(getFriendlyErrorMessage(error));
    } finally { setSaving(false); }
  };

  return <Card id="applicant-profile">
    <h3 className="section-title">Applicant profile</h3>
    <p className="text-sm text-text-muted">Organizers use this information to review attendee applications and speaker proposals. Only you and event administrators can see it.</p>
    {incomplete ? <Alert tone="warning" title="Complete your profile">Complete the required fields before applying. You will return to your application after saving.</Alert> : null}
    <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={submit} noValidate>
      <SelectField id="profile-occupation" label="Current status" required value={values.occupation_status} error={errors.occupation_status} onChange={(e) => update('occupation_status', e.target.value as ProfileForm['occupation_status'])}>
        <option value="">Choose...</option><option value="student">Student</option><option value="working">Working</option>
      </SelectField>
      {values.occupation_status === 'student' ? <TextInput id="profile-school" label="School" required value={values.school_name} error={errors.school_name} onChange={(e) => update('school_name', e.target.value)} /> : null}
      {values.occupation_status === 'working' ? <><TextInput id="profile-job-title" label="Job title" required value={values.job_title} error={errors.job_title} onChange={(e) => update('job_title', e.target.value)} /><TextInput id="profile-company" label="Company (optional)" value={values.company_name} error={errors.company_name} onChange={(e) => update('company_name', e.target.value)} /></> : null}
      <SelectField id="profile-experience" label="Cloud experience" required value={values.cloud_experience_band} error={errors.cloud_experience_band} onChange={(e) => update('cloud_experience_band', e.target.value as ProfileForm['cloud_experience_band'])}>
        <option value="">Choose...</option><option value="lt_1">Less than 1 year</option><option value="1_3">1–3 years</option><option value="3_5">3–5 years</option><option value="gt_5">More than 5 years</option>
      </SelectField>
      <TextInput id="profile-linkedin" label={<span style={BRAND_LABEL_STYLE}><LinkedInIcon />LinkedIn URL</span>} type="url" required placeholder="https://www.linkedin.com/in/..." value={values.linkedin_url} error={errors.linkedin_url} onChange={(e) => update('linkedin_url', e.target.value)} />
      <TextInput id="profile-facebook" label={<span style={BRAND_LABEL_STYLE}><FacebookIcon />Facebook URL</span>} type="url" required placeholder="https://www.facebook.com/..." value={values.facebook_url} error={errors.facebook_url} onChange={(e) => update('facebook_url', e.target.value)} />
      {formError ? <Alert tone="destructive">{formError}</Alert> : null}{saved ? <Alert tone="success">Profile saved.</Alert> : null}
      <div className="ui-flex ui-justify-end"><Button type="submit" loading={saving}>Save applicant profile</Button></div>
    </form>
  </Card>;
}
