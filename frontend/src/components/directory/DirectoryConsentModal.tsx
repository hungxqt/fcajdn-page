import { profileLinkHref } from '../../lib/profileLinks';
import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Checkbox } from '../ui/Checkbox';
import { TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { TagMultiSelect } from '../ui/TagMultiSelect';
import { DirectoryMemberCard } from './DirectoryMemberCard';
import { upsertMyDirectoryConsent, withdrawMyDirectoryConsent } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import { countChars } from '../../lib/validation';
import type { DirectoryConsentView, DirectoryMemberView, TagSuggestionView } from '../../types/api';

const NOTE_MAX_CHARS = 140;

export interface DirectoryConsentModalProps {
  open: boolean;
  onClose: () => void;
  eventId: string;
  eventTitle: string;
  consent: DirectoryConsentView;
  suggestions: TagSuggestionView[];
  onUpdated: (next: DirectoryConsentView) => void;
}

function DirectoryConsentForm({
  onClose,
  eventId,
  eventTitle,
  consent,
  suggestions,
  onUpdated,
}: Omit<DirectoryConsentModalProps, 'open'>) {
  const linkedinHref = profileLinkHref('linkedin', consent.profile_preview.linkedin_url);
  const canShareLinkedin = Boolean(linkedinHref) || (consent.opted_in && consent.show_linkedin);
  const [optedIn, setOptedIn] = useState(consent.opted_in);
  const [shareLinkedin, setShareLinkedin] = useState(consent.show_linkedin && canShareLinkedin);
  const [showGithub, setShowGithub] = useState(consent.show_github);
  const [focusTags, setFocusTags] = useState<string[]>(consent.focus_tags);
  const [networkingNote, setNetworkingNote] = useState(consent.networking_note ?? '');
  const [saveTagsToProfile, setSaveTagsToProfile] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  const noteChars = countChars(networkingNote);
  const showLinkedin = shareLinkedin && canShareLinkedin;
  const previewMember: DirectoryMemberView = {
    member_id: 'preview',
    name: consent.profile_preview.name,
    has_avatar: consent.profile_preview.has_avatar,
    avatar_version: consent.profile_preview.avatar_version,
    role_badges: consent.profile_preview.role_badges.length > 0
      ? consent.profile_preview.role_badges
      : ['attendee'],
    headline: consent.profile_preview.headline,
    job_title: consent.profile_preview.job_title,
    company_name: consent.profile_preview.company_name,
    occupation_status: consent.profile_preview.occupation_status,
    cloud_experience_band: consent.profile_preview.cloud_experience_band,
    linkedin_url: showLinkedin ? linkedinHref ?? null : null,
    github_url: showGithub ? consent.profile_preview.github_url : null,
    focus_tags: focusTags,
    networking_note: networkingNote.trim() || null,
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setErrorMsg(null);
    setFieldErrors({});

    if (networkingNote.includes('\0') || /[\r\n]/.test(networkingNote)) {
      setFieldErrors({ networking_note: 'Networking note must be single-line without line breaks.' });
      return;
    }
    if (noteChars > NOTE_MAX_CHARS) {
      setFieldErrors({ networking_note: `Networking note must not exceed ${NOTE_MAX_CHARS} characters.` });
      return;
    }

    setBusy(true);
    try {
      const updated = await upsertMyDirectoryConsent(eventId, {
        opted_in: optedIn,
        show_linkedin: showLinkedin,
        show_github: showGithub,
        focus_tags: focusTags,
        networking_note: networkingNote.trim() || null,
        save_tags_to_profile: saveTagsToProfile,
      });
      onUpdated(updated);
      onClose();
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (Object.keys(fields).length > 0) {
        setFieldErrors(fields);
      } else {
        setErrorMsg(getFriendlyErrorMessage(err));
      }
    } finally {
      setBusy(false);
    }
  };

  const handleWithdraw = async () => {
    if (busy) return;
    setBusy(true);
    setErrorMsg(null);
    setFieldErrors({});
    try {
      const updated = await withdrawMyDirectoryConsent(eventId);
      onUpdated(updated);
      onClose();
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const cannotOptInReason = !consent.directory_enabled
    ? 'The organizer has turned off new listings for this event.'
    : !consent.can_opt_in
      ? 'Only confirmed participants of this event can list a card in the directory.'
      : null;

  return (
    <form className="ui-flex ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
      <p className="m-0 text-sm text-text-muted">
        Choose whether to share a networking card with other confirmed participants and staff of{' '}
        <strong className="text-text-strong">{eventTitle}</strong>. Your email address and Facebook link
        are never shared in the directory.
      </p>

      {cannotOptInReason && !optedIn ? (
        <Alert tone="info">{cannotOptInReason}</Alert>
      ) : null}

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      <div className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-3.5">
        <Checkbox
          id="dir-consent-opted-in"
          checked={optedIn}
          disabled={busy || (!consent.can_opt_in && !optedIn)}
          onCheckedChange={(checked) => setOptedIn(checked === true)}
        />
        <div className="flex flex-col gap-0.5">
          <label htmlFor="dir-consent-opted-in" className="text-sm font-semibold text-text-strong">
            List my profile in this event’s Attendee Networking Directory
          </label>
          <span className="text-xs text-text-muted">
            You can turn this off at any time to hide your card immediately.
          </span>
        </div>
      </div>

      <div className="ui-flex ui-flex-col ui-gap-2.5">
        <p className="m-0 text-sm font-medium text-text-strong">Profile links to include</p>
        <div className="ui-flex ui-items-center ui-gap-3">
          <Checkbox
            id="dir-show-linkedin"
            checked={showLinkedin}
            disabled={busy || (!linkedinHref && !showLinkedin)}
            onCheckedChange={(checked) => setShareLinkedin(checked === true)}
          />
          <label htmlFor="dir-show-linkedin" className="text-sm text-text-default">
            Show my LinkedIn link
            {!linkedinHref ? (
              <span className="ml-1.5 text-xs text-text-muted">
                (A valid LinkedIn link is required ·{' '}
                <Link to={`${ACCOUNT_PATHS.profile}#profile-linkedin`} className="underline">
                  Add or fix in Profile
                </Link>
                )
              </span>
            ) : null}
          </label>
        </div>
        <div className="ui-flex ui-items-center ui-gap-3">
          <Checkbox
            id="dir-show-github"
            checked={showGithub}
            disabled={busy || !consent.profile_preview.has_github_url}
            onCheckedChange={(checked) => setShowGithub(checked === true)}
          />
          <label htmlFor="dir-show-github" className="text-sm text-text-default">
            Show my GitHub link
            {!consent.profile_preview.has_github_url ? (
              <span className="ml-1.5 text-xs text-text-muted">
                (No GitHub URL saved yet ·{' '}
                <Link to={`${ACCOUNT_PATHS.profile}#speaker-profile`} className="underline">
                  Add in Profile
                </Link>
                )
              </span>
            ) : null}
          </label>
        </div>
      </div>

      <TagMultiSelect
        id="dir-focus-tags"
        label="AWS & cloud focus topics (up to 8)"
        value={focusTags}
        onChange={setFocusTags}
        suggestions={suggestions}
        maxTags={8}
        disabled={busy}
        error={fieldErrors.focus_tags}
        hint="Press Enter or comma to add custom tags, or pick suggested topics below."
      />

      {consent.can_opt_in ? (
        <div className="ui-flex ui-items-center ui-gap-3">
          <Checkbox
            id="dir-save-tags-profile"
            checked={saveTagsToProfile}
            disabled={busy}
            onCheckedChange={(checked) => setSaveTagsToProfile(checked === true)}
          />
          <label htmlFor="dir-save-tags-profile" className="text-sm text-text-default">
            Also save these focus tags to my account interests for future events
          </label>
        </div>
      ) : null}

      <TextInput
        id="dir-networking-note"
        label="Short networking note (optional)"
        maxLength={NOTE_MAX_CHARS}
        disabled={busy}
        value={networkingNote}
        placeholder="e.g., Looking to connect with builders running Rust or Serverless workloads in Da Nang"
        onChange={(e) => {
          setNetworkingNote(e.target.value);
          if (fieldErrors.networking_note) {
            setFieldErrors((prev) => ({ ...prev, networking_note: '' }));
          }
        }}
        error={fieldErrors.networking_note || undefined}
        hint={`${noteChars} / ${NOTE_MAX_CHARS} characters`}
      />

      <div className="directory-preview-panel">
        <p className="m-0 mb-2 text-xs font-semibold uppercase tracking-wide text-text-muted">
          {optedIn ? 'Live card preview (visible to event participants)' : 'Preview (currently hidden from directory)'}
        </p>
        <DirectoryMemberCard
          eventId={eventId}
          member={previewMember}
          suggestions={suggestions}
          previewMode
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-solid border-border-hairline pt-3">
        {consent.opted_in ? (
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={() => void handleWithdraw()}
          >
            Withdraw from directory
          </Button>
        ) : (
          <span />
        )}
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" variant="secondary" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="submit"
            loading={busy}
            disabled={busy || (!consent.can_opt_in && optedIn)}
          >
            Save directory settings
          </Button>
        </div>
      </div>
    </form>
  );
}

export function DirectoryConsentModal({
  open,
  onClose,
  eventId,
  eventTitle,
  consent,
  suggestions,
  onUpdated,
}: DirectoryConsentModalProps) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      title="Attendee directory visibility"
      size="lg"
    >
      {open ? (
        <DirectoryConsentForm
          key={`${eventId}:${consent.updated_at ?? 'new'}:${consent.opted_in ? '1' : '0'}`}
          onClose={onClose}
          eventId={eventId}
          eventTitle={eventTitle}
          consent={consent}
          suggestions={suggestions}
          onUpdated={onUpdated}
        />
      ) : null}
    </Modal>
  );
}
