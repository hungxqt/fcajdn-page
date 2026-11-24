import { useEffect, useState, type FormEvent } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput, TextareaField } from '../ui/FormFields';
import { updateMyProfile } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  countChars,
  HEADLINE_MAX_LENGTH,
  SPEAKER_BIO_MAX_LENGTH,
  validateHeadline,
  validateHttpsProfileUrl,
  validateSpeakerBio,
} from '../../lib/validation';
import type { UserView } from '../../types/api';

type SpeakerProfileField =
  | 'headline'
  | 'default_speaker_bio'
  | 'github_url'
  | 'linkedin_url'
  | 'website_url';

export interface SpeakerProfileCardProps {
  user: UserView | null;
  onUserUpdated: (user: UserView) => void;
  onDirtyChange?: (dirty: boolean) => void;
}

export function SpeakerProfileCard({ user, onUserUpdated, onDirtyChange }: SpeakerProfileCardProps) {
  const [headline, setHeadline] = useState(() => user?.headline ?? '');
  const [defaultBio, setDefaultBio] = useState(() => user?.default_speaker_bio ?? '');
  const [githubUrl, setGithubUrl] = useState(() => user?.github_url ?? '');
  const [linkedinUrl, setLinkedinUrl] = useState(() => user?.linkedin_url ?? '');
  const [websiteUrl, setWebsiteUrl] = useState(() => user?.website_url ?? '');

  const dirty = Boolean(
    user &&
      (headline !== (user.headline ?? '') ||
        defaultBio !== (user.default_speaker_bio ?? '') ||
        githubUrl !== (user.github_url ?? '') ||
        linkedinUrl !== (user.linkedin_url ?? '') ||
        websiteUrl !== (user.website_url ?? '')),
  );

  useEffect(() => {
    onDirtyChange?.(dirty);
    return () => onDirtyChange?.(false);
  }, [dirty, onDirtyChange]);

  const [saving, setSaving] = useState(false);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [clientErrors, setClientErrors] = useState<Partial<Record<SpeakerProfileField, string>>>({});
  const [serverErrors, setServerErrors] = useState<Record<string, string>>({});

  const validateSingleField = (field: SpeakerProfileField, value: string): string | null => {
    switch (field) {
      case 'headline':
        return validateHeadline(value);
      case 'default_speaker_bio':
        return validateSpeakerBio(value);
      case 'github_url':
        return validateHttpsProfileUrl(value, 'GitHub URL');
      case 'linkedin_url':
        return validateHttpsProfileUrl(value, 'LinkedIn URL');
      case 'website_url':
        return validateHttpsProfileUrl(value, 'Personal website');
    }
  };

  const handleFieldBlur = (field: SpeakerProfileField, value: string) => {
    const err = validateSingleField(field, value);
    setClientErrors((prev) => {
      const next = { ...prev };
      if (err) {
        next[field] = err;
      } else {
        delete next[field];
      }
      return next;
    });
  };

  const handleFieldChange = (
    field: SpeakerProfileField,
    nextValue: string,
    setter: (value: string) => void,
  ) => {
    setter(nextValue);
    setSuccessMsg(null);
    setClientErrors((prev) => {
      if (!prev[field]) return prev;
      const err = validateSingleField(field, nextValue);
      const next = { ...prev };
      if (err) {
        next[field] = err;
      } else {
        delete next[field];
      }
      return next;
    });
    setServerErrors((prev) => {
      if (!prev[field]) return prev;
      const next = { ...prev };
      delete next[field];
      return next;
    });
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSuccessMsg(null);
    setFormError(null);
    setServerErrors({});

    const nextClientErrors: Partial<Record<SpeakerProfileField, string>> = {};
    const fields: Array<[SpeakerProfileField, string]> = [
      ['headline', headline],
      ['default_speaker_bio', defaultBio],
      ['github_url', githubUrl],
      ['linkedin_url', linkedinUrl],
      ['website_url', websiteUrl],
    ];
    for (const [field, val] of fields) {
      const err = validateSingleField(field, val);
      if (err) nextClientErrors[field] = err;
    }

    setClientErrors(nextClientErrors);
    if (Object.keys(nextClientErrors).length > 0) {
      return;
    }

    setSaving(true);
    try {
      const updated = await updateMyProfile({
        headline: headline.trim() || null,
        default_speaker_bio: defaultBio.trim() || null,
        github_url: githubUrl.trim() || null,
        linkedin_url: linkedinUrl.trim() || null,
        website_url: websiteUrl.trim() || null,
      });
      setHeadline(updated.headline ?? '');
      setDefaultBio(updated.default_speaker_bio ?? '');
      setGithubUrl(updated.github_url ?? '');
      setLinkedinUrl(updated.linkedin_url ?? '');
      setWebsiteUrl(updated.website_url ?? '');
      onUserUpdated(updated);
      setSuccessMsg('Speaker profile updated.');
    } catch (apiErr) {
      const extracted = extractFieldErrors(apiErr);
      setServerErrors(extracted);
      if (Object.keys(extracted).length === 0) {
        setFormError(getFriendlyErrorMessage(apiErr));
      } else {
        setFormError('Review the highlighted fields below.');
      }
    } finally {
      setSaving(false);
    }
  };

  const mergedErrors: Partial<Record<SpeakerProfileField, string>> = {
    headline: clientErrors.headline ?? serverErrors.headline,
    default_speaker_bio: clientErrors.default_speaker_bio ?? serverErrors.default_speaker_bio,
    github_url: clientErrors.github_url ?? serverErrors.github_url,
    linkedin_url: clientErrors.linkedin_url ?? serverErrors.linkedin_url,
    website_url: clientErrors.website_url ?? serverErrors.website_url,
  };

  return (
    <Card id="speaker-profile">
      <h3 id="speaker-profile-heading" className="section-title">
        Default speaker profile
      </h3>
      <p className="mt-1 mb-4 text-sm text-text-subtle">
        Used to pre-fill future speaker proposals and displayed on your public speaker portfolio once
        a talk is approved.
      </p>

      <form
        aria-labelledby="speaker-profile-heading"
        className="form-stack"
        noValidate
        onSubmit={handleSubmit}
      >
        {formError ? <Alert tone="destructive">{formError}</Alert> : null}
        {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

        <TextInput
          id="speaker-headline"
          label="Headline"
          placeholder="Staff Software Engineer · Rust & Distributed Systems"
          value={headline}
          maxLength={HEADLINE_MAX_LENGTH}
          onChange={(e) => handleFieldChange('headline', e.target.value, setHeadline)}
          onBlur={() => handleFieldBlur('headline', headline)}
          error={mergedErrors.headline}
          hint={`Up to ${HEADLINE_MAX_LENGTH} characters.`}
        />

        <div>
          <TextareaField
            id="speaker-default-bio"
            label="Default speaker bio"
            placeholder="Share your background, topics you enjoy speaking about, or past talks..."
            value={defaultBio}
            rows={4}
            onChange={(e) =>
              handleFieldChange('default_speaker_bio', e.target.value, setDefaultBio)
            }
            onBlur={() => handleFieldBlur('default_speaker_bio', defaultBio)}
            error={mergedErrors.default_speaker_bio}
            hint={`Up to ${SPEAKER_BIO_MAX_LENGTH} characters.`}
          />
          <div className="mt-1 text-end text-xs tabular-nums text-text-subtle">
            {countChars(defaultBio)} / {SPEAKER_BIO_MAX_LENGTH}
          </div>
        </div>

        <TextInput
          id="speaker-github-url"
          label="GitHub URL"
          type="url"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="https://github.com/your-handle"
          value={githubUrl}
          onChange={(e) => handleFieldChange('github_url', e.target.value, setGithubUrl)}
          onBlur={() => handleFieldBlur('github_url', githubUrl)}
          error={mergedErrors.github_url}
          hint="Must begin with https://."
        />

        <TextInput
          id="speaker-linkedin-url"
          label="LinkedIn URL"
          type="url"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="https://www.linkedin.com/in/your-handle"
          value={linkedinUrl}
          onChange={(e) => handleFieldChange('linkedin_url', e.target.value, setLinkedinUrl)}
          onBlur={() => handleFieldBlur('linkedin_url', linkedinUrl)}
          error={mergedErrors.linkedin_url}
          hint="Must begin with https://."
        />

        <TextInput
          id="speaker-website-url"
          label="Personal website"
          type="url"
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="https://example.com"
          value={websiteUrl}
          onChange={(e) => handleFieldChange('website_url', e.target.value, setWebsiteUrl)}
          onBlur={() => handleFieldBlur('website_url', websiteUrl)}
          error={mergedErrors.website_url}
          hint="Must begin with https://."
        />

        <div className="flex justify-end">
          <Button type="submit" loading={saving}>
            Save speaker profile
          </Button>
        </div>
      </form>
    </Card>
  );
}
