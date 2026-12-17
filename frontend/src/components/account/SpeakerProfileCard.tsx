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
import { handleAccountSectionLink, useAccountFormDisclosure, useProfileErrorFocus } from './accountFocus';
import type { UpdateMeProfilePayload, UserView } from '../../types/api';

type SpeakerProfileField =
  | 'headline'
  | 'default_speaker_bio'
  | 'github_url'
  | 'website_url';

export interface SpeakerProfileCardProps {
  user: UserView | null;
  onUserUpdated: (user: UserView) => void;
  onDirtyChange?: (dirty: boolean) => void;
  saveBlocked?: boolean;
  fieldFragmentKey?: string;
  saveProfile?: (payload: UpdateMeProfilePayload) => Promise<UserView>;
}

const initialSpeakerProfile = (user: UserView | null): Record<SpeakerProfileField, string> => ({
  headline: user?.headline ?? '',
  default_speaker_bio: user?.default_speaker_bio ?? '',
  github_url: user?.github_url ?? '',
  website_url: user?.website_url ?? '',
});

export function SpeakerProfileCard({
  user, onUserUpdated, onDirtyChange, saveBlocked, fieldFragmentKey, saveProfile = updateMyProfile,
}: SpeakerProfileCardProps) {
  const { open: speakerOpen, setOpen: setSpeakerOpen, triggerRef: speakerTriggerRef, panelRef: speakerPanelRef } =
    useAccountFormDisclosure(fieldFragmentKey);
  const [draft, setDraft] = useState<Partial<Record<SpeakerProfileField, string>>>({});
  const { formRef, focusFirstError } = useProfileErrorFocus();
  const baseline = initialSpeakerProfile(user);
  const values = { ...baseline, ...draft };
  const { headline, default_speaker_bio: defaultBio, github_url: githubUrl, website_url: websiteUrl } = values;
  const linkedinUrl = user?.profile ? user.profile.linkedin_url : user?.linkedin_url;
  const dirty = Object.entries(values).some(
    ([field, value]) => value.trim() !== baseline[field as SpeakerProfileField].trim(),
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
  ) => {
    setDraft((current) => {
      const updated = { ...current, [field]: nextValue };
      if (nextValue === baseline[field]) delete updated[field];
      return updated;
    });
    setSuccessMsg(null);
    setClientErrors((prev) => {
      if (!prev[field] && !serverErrors[field]) return prev;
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
    if (saveBlocked || saving) return;
    setSuccessMsg(null);
    setFormError(null);
    setServerErrors({});

    const nextClientErrors: Partial<Record<SpeakerProfileField, string>> = {};
    const fields: Array<[SpeakerProfileField, string]> = [
      ['headline', headline],
      ['default_speaker_bio', defaultBio],
      ['github_url', githubUrl],
      ['website_url', websiteUrl],
    ];
    for (const [field, val] of fields) {
      const err = validateSingleField(field, val);
      if (err) nextClientErrors[field] = err;
    }

    setClientErrors(nextClientErrors);
    if (Object.keys(nextClientErrors).length > 0) {
      focusFirstError();
      return;
    }

    setSaving(true);
    try {
      const updated = await saveProfile({
        headline: headline.trim() || null,
        default_speaker_bio: defaultBio.trim() || null,
        github_url: githubUrl.trim() || null,
        website_url: websiteUrl.trim() || null,
      });
      setDraft({});
      onUserUpdated(updated);
      setSuccessMsg('Speaker profile updated.');
    } catch (apiErr) {
      const extracted = extractFieldErrors(apiErr);
      setServerErrors(extracted);
      focusFirstError();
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
    website_url: clientErrors.website_url ?? serverErrors.website_url,
  };

  return (
    <Card id="speaker-profile">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="speaker-profile-heading" className="section-title mb-0">
          Default speaker profile
        </h2>
        <Button
          ref={speakerTriggerRef}
          variant="outline"
          disabled={saving}
          aria-expanded={speakerOpen}
          aria-controls="speaker-profile-form"
          onClick={() => setSpeakerOpen(!speakerOpen)}
        >
          Edit speaker profile
        </Button>
      </div>
      <p className="mt-1 mb-4 text-sm text-text-subtle">
        Used to pre-fill future speaker proposals and displayed on your public speaker portfolio once you have an approved talk at a published or completed event.
      </p>

      <div className="min-w-0">
        <p className="m-0 font-medium text-text-strong">LinkedIn URL</p>
        <p className="m-0 break-all text-sm text-text-subtle">{linkedinUrl || 'No LinkedIn URL saved.'}</p>
        <a className="account-inline-link" href="#profile-linkedin" onClick={handleAccountSectionLink}>Edit LinkedIn URL</a>
      </div>
      <div id="speaker-profile-form" ref={speakerPanelRef} hidden={!speakerOpen} className="pt-4">
        <form
          ref={formRef}
          aria-labelledby="speaker-profile-heading"
          noValidate
          onSubmit={handleSubmit}
        >
          <fieldset disabled={saving} className="form-stack m-0 min-w-0 border-0 p-0">
            {formError ? <Alert tone="destructive">{formError}</Alert> : null}
            {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

            <TextInput
              id="speaker-headline"
              label="Headline"
              placeholder="Staff Software Engineer · Rust & Distributed Systems"
              value={headline}
              maxLength={HEADLINE_MAX_LENGTH}
              onChange={(e) => handleFieldChange('headline', e.target.value)}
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
                  handleFieldChange('default_speaker_bio', e.target.value)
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
              onChange={(e) => handleFieldChange('github_url', e.target.value)}
              onBlur={() => handleFieldBlur('github_url', githubUrl)}
              error={mergedErrors.github_url}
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
              onChange={(e) => handleFieldChange('website_url', e.target.value)}
              onBlur={() => handleFieldBlur('website_url', websiteUrl)}
              error={mergedErrors.website_url}
              hint="Must begin with https://."
            />

            <div className="flex justify-end">
              <Button type="submit" loading={saving} disabled={saveBlocked}>
                Save speaker profile
              </Button>
            </div>
          </fieldset>
        </form>
      </div>
    </Card>
  );
}
