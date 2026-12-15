import { useEffect, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { FacebookIcon, LinkedInIcon } from '../ui/BrandIcons';
import { Card } from '../ui/Card';
import { SelectField, TextInput } from '../ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import { getSpeakerPortfolio } from '../../lib/api';
import { safeInternalPath } from '../../lib/redirect';
import { useProfileErrorFocus } from './accountFocus';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import type { CloudExperienceBand, OccupationStatus, ProfileUpdatePayload, UserView } from '../../types/api';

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

const initialProfile = (user: UserView | null): ProfileForm => ({
  occupation_status: asOccupationStatus(user?.profile?.occupation_status),
  school_name: user?.profile?.school_name ?? '',
  cloud_experience_band: asCloudExperienceBand(user?.profile?.cloud_experience_band),
  job_title: user?.profile?.job_title ?? '',
  company_name: user?.profile?.company_name ?? '',
  linkedin_url: user?.profile?.linkedin_url ?? user?.linkedin_url ?? '',
  facebook_url: user?.profile?.facebook_url ?? '',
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

function toPayload(values: ProfileForm): ProfileUpdatePayload {
  const student = values.occupation_status === 'student';
  return {
    occupation_status: values.occupation_status || null,
    school_name: student ? values.school_name.trim() : '',
    cloud_experience_band: values.cloud_experience_band || null,
    job_title: student ? '' : values.job_title.trim(),
    company_name: student ? '' : values.company_name.trim(),
    linkedin_url: values.linkedin_url.trim(),
    facebook_url: values.facebook_url.trim(),
  };
}

export function ApplicantProfileSection({
  incomplete,
  next,
  onDirtyChange,
  onSavedNext,
  saveProfile,
  saveBlocked,
}: {
  incomplete: boolean;
  next: string | null;
  onDirtyChange: (dirty: boolean) => void;
  onSavedNext: (next: string) => void;
  saveProfile: (payload: ProfileUpdatePayload) => Promise<UserView>;
  saveBlocked: boolean;
}) {
  const { user, setUserDirectly } = useAuth();
  const [draft, setDraft] = useState<Partial<ProfileForm>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [publicProfileId, setPublicProfileId] = useState<string | null>(null);
  const { formRef, focusFirstError } = useProfileErrorFocus();
  const userId = user?.id;
  const baseline = initialProfile(user);
  const values = { ...baseline, ...draft };
  const dirty = Boolean(user && JSON.stringify(toPayload(values)) !== JSON.stringify(toPayload(baseline)));

  useEffect(() => {
    onDirtyChange(dirty);
    return () => onDirtyChange(false);
  }, [dirty, onDirtyChange]);

  useEffect(() => {
    if (!userId) return;
    const controller = new AbortController();
    void getSpeakerPortfolio(userId, controller.signal).then(() => {
      if (!controller.signal.aborted) setPublicProfileId(userId);
    }).catch(() => {
      // A missing or unavailable public page has no link to show.
    });
    return () => controller.abort();
  }, [userId]);

  if (!user) return null;

  const update = <K extends keyof ProfileForm>(key: K, value: ProfileForm[K]) => {
    setDraft((current) => {
      const updated = { ...current, [key]: value };
      if (value === baseline[key]) delete updated[key];
      return updated;
    });
    setErrors((current) => {
      const updated = { ...current };
      const validated = validate({ ...values, [key]: value });
      const affected = key === 'occupation_status' ? [key, 'school_name', 'job_title', 'company_name'] : [key];
      for (const field of affected) {
        if (!current[field]) continue;
        if (validated[field]) updated[field] = validated[field];
        else delete updated[field];
      }
      return updated;
    });
    setSaved(false);
    setFormError(null);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saveBlocked) return;
    const nextErrors = validate(values);
    setErrors(nextErrors);
    setFormError(null);
    setSaved(false);
    if (Object.keys(nextErrors).length) {
      focusFirstError();
      return;
    }
    setSaving(true);
    try {
      const updated = await saveProfile(toPayload(values));
      setDraft({});
      setUserDirectly(updated);
      const nextPath = safeInternalPath(next);
      setSaved(true);
      if (nextPath) onSavedNext(nextPath);
    } catch (error) {
      const fieldErrors = extractFieldErrors(error);
      setErrors(fieldErrors);
      if (Object.keys(fieldErrors).length > 0) {
        focusFirstError();
      } else {
        setFormError(getFriendlyErrorMessage(error));
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <Card id="applicant-profile" role="region" aria-labelledby="applicant-profile-heading">
      <h2 id="applicant-profile-heading" className="section-title">Applicant profile</h2>
      <p className="text-sm text-text-muted">
        Organizers use this information to review attendee applications and speaker proposals.
      </p>
      {incomplete ? (
        <Alert tone="warning" title="Complete your profile">
          Complete the required fields before applying. You will return to your application after saving.
        </Alert>
      ) : null}
      <form ref={formRef} onSubmit={submit} noValidate>
        <fieldset disabled={saving} className="form-stack m-0 min-w-0 border-0 p-0">
          <SelectField
            id="profile-occupation"
            label="Current status"
            required
            value={values.occupation_status}
            error={errors.occupation_status}
            onChange={(event) => update('occupation_status', asOccupationStatus(event.target.value))}
          >
            <option value="">Choose...</option>
            <option value="student">Student</option>
            <option value="working">Working</option>
          </SelectField>
          {values.occupation_status === 'student' ? (
            <TextInput
              id="profile-school"
              label="School"
              required
              value={values.school_name}
              error={errors.school_name}
              onChange={(event) => update('school_name', event.target.value)}
            />
          ) : null}
          {values.occupation_status === 'working' ? (
            <>
              <TextInput
                id="profile-job-title"
                label="Job title"
                required
                value={values.job_title}
                error={errors.job_title}
                onChange={(event) => update('job_title', event.target.value)}
              />
              <TextInput
                id="profile-company"
                label="Company (optional)"
                value={values.company_name}
                error={errors.company_name}
                onChange={(event) => update('company_name', event.target.value)}
              />
            </>
          ) : null}
          <SelectField
            id="profile-experience"
            label="Cloud experience"
            required
            value={values.cloud_experience_band}
            error={errors.cloud_experience_band}
            onChange={(event) => update('cloud_experience_band', asCloudExperienceBand(event.target.value))}
          >
            <option value="">Choose...</option>
            <option value="lt_1">Less than 1 year</option>
            <option value="1_3">1–3 years</option>
            <option value="3_5">3–5 years</option>
            <option value="gt_5">More than 5 years</option>
          </SelectField>
          <div>
            <TextInput
              id="profile-linkedin"
              label={<span className="inline-flex items-center gap-3"><LinkedInIcon />LinkedIn URL</span>}
              type="url"
              required
              aria-describedby="profile-linkedin-visibility"
              placeholder="https://www.linkedin.com/in/..."
              value={values.linkedin_url}
              error={errors.linkedin_url}
              onChange={(event) => update('linkedin_url', event.target.value)}
            />
            <p id="profile-linkedin-visibility" className="m-0 mt-1.5 text-xs leading-body-sm text-text-subtle">
              Your LinkedIn link appears on your public speaker profile once you have an approved talk at a published or completed event.
            </p>
            {publicProfileId === userId ? (
              <Link className="account-inline-link" to={`/speakers/${encodeURIComponent(user.id)}`}>View my public profile</Link>
            ) : null}
          </div>
          <TextInput
            id="profile-facebook"
            label={<span className="inline-flex items-center gap-3"><FacebookIcon />Facebook URL</span>}
            type="url"
            required
            placeholder="https://www.facebook.com/..."
            value={values.facebook_url}
            error={errors.facebook_url}
            onChange={(event) => update('facebook_url', event.target.value)}
          />
          {formError ? <Alert tone="destructive">{formError}</Alert> : null}
          {saved ? <Alert tone="success">Applicant profile saved.</Alert> : null}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span role="status" className="text-sm text-text-muted">
              {dirty ? 'Unsaved applicant profile changes' : ''}
            </span>
            <Button type="submit" loading={saving} disabled={saveBlocked}>Save applicant profile</Button>
          </div>
        </fieldset>
      </form>
    </Card>
  );
}
