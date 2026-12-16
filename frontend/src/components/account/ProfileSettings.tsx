import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { ApplicantProfileSection } from './ApplicantProfileSection';
import { AvatarEditor } from './AvatarEditor';
import { MemberProfileSettingsSection } from './MemberProfileSettingsSection';
import { SpeakerProfileCard } from './SpeakerProfileCard';
import { handleAccountSectionLink, useProfileErrorFocus } from './accountFocus';
import { StatusPill } from '../ui/StatusPill';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';
import { TagMultiSelect } from '../ui/TagMultiSelect';
import { Toggle } from '../ui/Toggle';
import { useAuth } from '../../context/AuthContext';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { apiFetch, getTagSuggestions } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateName } from '../../lib/validation';
import type { ProfileUpdatePayload, TagSuggestionView, UpdateMeProfilePayload, UserView } from '../../types/api';

const speakerFieldFragments = new Set([
  '#speaker-headline',
  '#speaker-default-bio',
  '#speaker-github-url',
  '#speaker-website-url',
]);

export function ProfileSettings() {
  const { user, setUserDirectly } = useAuth();
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const { hash, key } = useLocation();
  const [draftName, setDraftName] = useState<string | null>(null);
  const [nameMsg, setNameMsg] = useState<string | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const [nameRequestError, setNameRequestError] = useState<string | null>(null);
  const [applicantDirty, setApplicantDirty] = useState(false);
  const [speakerDirty, setSpeakerDirty] = useState(false);
  const [communityDirty, setCommunityDirty] = useState(false);
  const [draftInterests, setDraftInterests] = useState<string[] | null>(null);
  const [tagSuggestions, setTagSuggestions] = useState<TagSuggestionView[]>([]);
  const [interestsMsg, setInterestsMsg] = useState<string | null>(null);
  const [interestsError, setInterestsError] = useState<string | null>(null);
  const [personalizationMsg, setPersonalizationMsg] = useState<string | null>(null);
  const [personalizationError, setPersonalizationError] = useState<string | null>(null);
  const [returnTo, setReturnTo] = useState<{ path: string } | null>(null);
  const attemptedReturn = useRef(returnTo);
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const { formRef, focusFirstError } = useProfileErrorFocus();
  const name = draftName ?? user?.name ?? '';
  const nameDirty = name.trim() !== (user?.name ?? '');
  const baselineInterests = user?.technical_interests ?? [];
  const interests = draftInterests ?? baselineInterests;
  const interestsDirty = JSON.stringify(interests) !== JSON.stringify(baselineInterests);
  const hasUnsavedChanges = nameDirty || applicantDirty || speakerDirty || interestsDirty || communityDirty;
  const { dialog } = useUnsavedChangesGuard(hasUnsavedChanges);

  useEffect(() => {
    const controller = new AbortController();
    getTagSuggestions(controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) setTagSuggestions(res.tags);
      })
      .catch(() => {
        // Suggestions are optional helpers.
      });
    return () => controller.abort();
  }, []);

  useEffect(() => {
    if (!returnTo || applicantDirty) return;
    // Ask once while drafts remain, then resume the application when they are saved or reverted.
    if (hasUnsavedChanges && attemptedReturn.current === returnTo) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled) return;
      attemptedReturn.current = returnTo;
      void navigate(returnTo.path, { replace: true });
    });
    return () => { cancelled = true; };
  }, [applicantDirty, hasUnsavedChanges, navigate, returnTo]);

  // PATCH returns the whole user. Serialize profile writes so older responses cannot replace newer data.
  const saveProfile = async (body: ProfileUpdatePayload & UpdateMeProfilePayload) => {
    if (savingRef.current) throw new Error('Wait for the current save to finish.');
    savingRef.current = true;
    setSaving(true);
    try {
      return await apiFetch<UserView>('/api/v1/me', { method: 'PATCH', body });
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const handleSaveName = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    setNameMsg(null);
    setNameRequestError(null);
    const error = validateName(name);
    setNameError(error);
    if (error) {
      focusFirstError();
      return;
    }
    try {
      const updated = await saveProfile({ name: name.trim() });
      setDraftName(null);
      setUserDirectly(updated);
      setNameMsg('Display name updated.');
    } catch (apiError) {
      const fieldError = extractFieldErrors(apiError).name;
      if (fieldError) {
        setNameError(fieldError);
        focusFirstError();
      } else {
        setNameRequestError(getFriendlyErrorMessage(apiError));
      }
    }
  };

  const handleSaveInterests = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    setInterestsMsg(null);
    setInterestsError(null);
    try {
      const updated = await saveProfile({ technical_interests: interests });
      setDraftInterests(null);
      setUserDirectly(updated);
      setInterestsMsg('Technical interests updated.');
    } catch (apiError) {
      const fieldError = extractFieldErrors(apiError).technical_interests;
      setInterestsError(fieldError ?? getFriendlyErrorMessage(apiError));
    }
  };

  const personalizationEnabled = user?.personalization_enabled ?? true;
  const handleTogglePersonalization = async (nextEnabled: boolean) => {
    if (saving) return;
    setPersonalizationMsg(null);
    setPersonalizationError(null);
    try {
      const updated = await saveProfile({ personalization_enabled: nextEnabled });
      setUserDirectly(updated);
      setPersonalizationMsg(
        nextEnabled
          ? 'Personalized event recommendations turned on.'
          : 'Personalized event recommendations turned off. Discovery shows chronological upcoming events.',
      );
    } catch (apiError) {
      setPersonalizationError(getFriendlyErrorMessage(apiError));
    }
  };

  return (
    <section id="profile-details" className="account-group" aria-label="Profile details">
      <AvatarEditor />
      <nav className="account-section-links" aria-label="On this page">
        <a href="#technical-interests" onClick={handleAccountSectionLink}>Technical interests</a>
        <a href="#personalization" onClick={handleAccountSectionLink}>Personalization</a>
        <a href="#applicant-profile" onClick={handleAccountSectionLink}>Applicant profile</a>
        <a href="#speaker-profile" onClick={handleAccountSectionLink}>Speaker profile</a>
        <a href="#member-profile" onClick={handleAccountSectionLink}>Community profile</a>
      </nav>
      <Card>
        <h2 id="display-name-heading" className="section-title">Display name</h2>
        <form ref={formRef} aria-labelledby="display-name-heading" className="ui-flex-col ui-gap-4" onSubmit={handleSaveName} noValidate>
          <TextInput
            id="profile-name"
            label="Full name"
            required
            disabled={saving}
            value={name}
            onChange={(event) => {
              const value = event.target.value;
              setDraftName(value === user?.name ? null : value);
              setNameMsg(null);
              setNameRequestError(null);
              if (nameError && !validateName(value)) setNameError(null);
            }}
            error={nameError ?? undefined}
          />
          {nameMsg ? <Alert tone="success">{nameMsg}</Alert> : null}
          {nameRequestError ? <Alert tone="destructive">{nameRequestError}</Alert> : null}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span role="status" className="text-sm text-text-muted">
              {nameDirty ? 'Unsaved display name' : ''}
            </span>
            <Button type="submit" disabled={saving}>Save display name</Button>
          </div>
        </form>
        {user ? (
          <div className="mt-4 flex flex-wrap items-center gap-2 text-sm text-text-muted">
            <StatusPill tone={user.role === 'admin' ? 'info' : 'done'}>{user.role === 'admin' ? 'Admin' : 'Member'}</StatusPill>
            <StatusPill tone={user.email_verified || user.verification?.status === 'verified' ? 'success' : 'warning'}>
              {user.email_verified || user.verification?.status === 'verified' ? 'Verified' : 'Not verified'}
            </StatusPill>
            <span>Joined {formatEventDateTime(user.created_at)}</span>
          </div>
        ) : null}
      </Card>
      <section id="technical-interests" aria-labelledby="technical-interests-title">
        <Card>
          <h2 id="technical-interests-title" className="section-title">Technical interests</h2>
          <p className="mt-1 mb-4 text-sm text-text-muted">
            Select up to 8 AWS &amp; cloud topics to prefill your event networking directory preferences.
          </p>
          <form className="ui-flex-col ui-gap-4" onSubmit={handleSaveInterests} noValidate>
            <TagMultiSelect
              id="profile-technical-interests"
              label="Topics & cloud domains"
              value={interests}
              onChange={(next) => {
                setDraftInterests(next);
                setInterestsMsg(null);
                setInterestsError(null);
              }}
              suggestions={tagSuggestions}
              maxTags={8}
              disabled={saving}
              error={interestsError ?? undefined}
              hint="Press Enter or comma to add custom tags, or pick suggested AWS domains."
            />
            {interestsMsg ? <Alert tone="success">{interestsMsg}</Alert> : null}
            <div className="flex flex-wrap items-center justify-between gap-3">
              <span role="status" className="text-sm text-text-muted">
                {interestsDirty ? 'Unsaved technical interests' : ''}
              </span>
              <Button type="submit" disabled={saving || !interestsDirty}>
                Save technical interests
              </Button>
            </div>
          </form>
          <section
            id="personalization"
            aria-labelledby="personalization-title"
            className="mt-6 border-t border-solid border-border-hairline pt-6"
          >
            <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
              <div className="max-w-xl">
                <h3
                  id="personalization-title"
                  className="ui-m-0 text-base font-semibold leading-heading text-text-strong"
                >
                  Personalized event recommendations
                </h3>
                <p id="personalization-help" className="ui-m-0 mt-1 text-sm text-text-muted">
                  Uses only your saved technical interests, followed series or topics, Topic Bank
                  votes, attendance history, and speaker profile to rank upcoming events. No
                  third-party tracking or cross-user sharing is used.
                </p>
              </div>
              <Toggle
                pressed={personalizationEnabled}
                onPressedChange={(next) => {
                  void handleTogglePersonalization(next);
                }}
                disabled={saving}
                aria-describedby="personalization-help"
                className="min-h-11 shrink-0 border border-solid border-border-default px-4 text-sm font-medium"
                data-slot="personalization-toggle"
              >
                {personalizationEnabled ? 'Recommendations: On' : 'Recommendations: Off'}
              </Toggle>
            </div>
            {personalizationMsg ? (
              <div className="mt-3">
                <Alert tone="success">{personalizationMsg}</Alert>
              </div>
            ) : null}
            {personalizationError ? (
              <div className="mt-3">
                <Alert tone="destructive">{personalizationError}</Alert>
              </div>
            ) : null}
          </section>
        </Card>
      </section>
      <ApplicantProfileSection
        incomplete={searchParams.get('incomplete') === '1'}
        next={searchParams.get('next')}
        onSavedNext={(path) => setReturnTo({ path })}
        onDirtyChange={setApplicantDirty}
        saveProfile={saveProfile}
        saveBlocked={saving}
      />
      <section aria-labelledby="speaker-profile-heading">
        <SpeakerProfileCard
          user={user}
          onUserUpdated={setUserDirectly}
          onDirtyChange={setSpeakerDirty}
          fieldFragmentKey={speakerFieldFragments.has(hash) ? key : undefined}
          saveProfile={saveProfile}
          saveBlocked={saving}
        />
        <p role="status" className="m-0 mt-2 text-sm text-text-muted empty:m-0">
          {speakerDirty ? 'Unsaved speaker profile changes' : ''}
        </p>
      </section>
      <MemberProfileSettingsSection
        user={user}
        tagSuggestions={tagSuggestions}
        saveBlocked={saving}
        onDirtyChange={setCommunityDirty}
      />
      {dialog}
    </section>
  );
}
