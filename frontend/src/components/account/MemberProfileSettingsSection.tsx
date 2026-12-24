import { useEffect, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Check, Copy, ExternalLink, Sparkles } from 'lucide-react';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { getMyMemberProfile, updateMyMemberProfile } from '../../lib/membersApi';
import type {
  MemberProfileSettingsView,
  MemberProfileVisibilityView,
  TagSuggestionView,
  UserView,
} from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextareaField } from '../ui/FormFields';
import { TagMultiSelect } from '../ui/TagMultiSelect';

const DEFAULT_VISIBILITY: MemberProfileVisibilityView = {
  show_bio_and_tags: true,
  show_professional_info: true,
  show_links: true,
  show_attendance_history: true,
  show_speaking_history: true,
  show_certificates: true,
  show_badges: true,
  show_volunteering: true,
};

function normalizeSettings(
  raw: Partial<MemberProfileSettingsView> | null | undefined,
  userId: string,
): MemberProfileSettingsView {
  return {
    public_profile_enabled: Boolean(raw?.public_profile_enabled),
    public_url: raw?.public_url || `/members/${userId}`,
    member_bio: raw?.member_bio ?? null,
    interest_tags: Array.isArray(raw?.interest_tags) ? raw.interest_tags : [],
    expertise_tags: Array.isArray(raw?.expertise_tags) ? raw.expertise_tags : [],
    visibility: raw?.visibility
      ? {
          ...DEFAULT_VISIBILITY,
          ...raw.visibility,
        }
      : { ...DEFAULT_VISIBILITY },
    technical_interests: Array.isArray(raw?.technical_interests) ? raw.technical_interests : [],
    legacy_import_suggestion: raw?.legacy_import_suggestion ?? null,
    leaderboard_opt_in: Boolean(raw?.leaderboard_opt_in),
    leaderboard_available: Boolean(raw?.leaderboard_available),
  };
}

const VISIBILITY_TOGGLES: Array<{
  key: keyof MemberProfileVisibilityView;
  label: string;
  description: string;
}> = [
  {
    key: 'show_bio_and_tags',
    label: 'Community bio & tags',
    description: 'Display your member bio, community interest tags, and expertise tags.',
  },
  {
    key: 'show_professional_info',
    label: 'Professional background',
    description: 'Show job title, company, occupation status, and cloud experience (never school name).',
  },
  {
    key: 'show_links',
    label: 'Public developer links',
    description: 'Display your GitHub, LinkedIn, and personal website URLs (never Facebook).',
  },
  {
    key: 'show_attendance_history',
    label: 'Attended events timeline',
    description: 'Show completed community events you attended and check-in confirmation.',
  },
  {
    key: 'show_speaking_history',
    label: 'Speaking & co-speaking history',
    description: 'List approved talks, co-speaker credits, and publicly shared slides.',
  },
  {
    key: 'show_certificates',
    label: 'Verified certificates',
    description: 'List verified attendee and speaker certificates with public verification links.',
  },
  {
    key: 'show_badges',
    label: 'Achievement badges',
    description: 'Show earned community badges and award dates.',
  },
  {
    key: 'show_volunteering',
    label: 'Volunteer contributions',
    description: 'Display completed volunteer roles on published or completed events.',
  },
];

export interface MemberProfileSettingsSectionProps {
  user: UserView | null;
  tagSuggestions?: TagSuggestionView[];
  saveBlocked?: boolean;
  onDirtyChange?: (dirty: boolean) => void;
}

export function MemberProfileSettingsSection({
  user,
  tagSuggestions = [],
  saveBlocked = false,
  onDirtyChange,
}: MemberProfileSettingsSectionProps) {
  const userId = user?.id ?? 'me';
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [settings, setSettings] = useState<MemberProfileSettingsView>(() =>
    normalizeSettings(null, userId),
  );
  const [publicEnabled, setPublicEnabled] = useState(false);
  const [memberBio, setMemberBio] = useState('');
  const [interestTags, setInterestTags] = useState<string[]>([]);
  const [expertiseTags, setExpertiseTags] = useState<string[]>([]);
  const [visibility, setVisibility] = useState<MemberProfileVisibilityView>({
    ...DEFAULT_VISIBILITY,
  });
  const [leaderboardOptIn, setLeaderboardOptIn] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  // The opt-in can only change while the profile is (or becomes) public; while it is private the
  // switch shows the stored choice and the PATCH leaves it alone (design 3.9, 5.2).
  const leaderboardEditable = settings.leaderboard_available && publicEnabled;
  const shownLeaderboardOptIn = leaderboardEditable ? leaderboardOptIn : settings.leaderboard_opt_in;
  const leaderboardChanged = leaderboardEditable && leaderboardOptIn !== settings.leaderboard_opt_in;

  const dirty = publicEnabled !== settings.public_profile_enabled
    || leaderboardChanged
    || memberBio.trim() !== (settings.member_bio ?? '').trim()
    || JSON.stringify(interestTags) !== JSON.stringify(settings.interest_tags)
    || JSON.stringify(expertiseTags) !== JSON.stringify(settings.expertise_tags)
    || VISIBILITY_TOGGLES.some(({ key }) => visibility[key] !== settings.visibility[key]);

  useEffect(() => {
    onDirtyChange?.(dirty);
    return () => onDirtyChange?.(false);
  }, [dirty, onDirtyChange]);

  function applySettingsToForm(next: MemberProfileSettingsView) {
    setSettings(next);
    setPublicEnabled(next.public_profile_enabled);
    setMemberBio(next.member_bio ?? '');
    setInterestTags(next.interest_tags);
    setExpertiseTags(next.expertise_tags);
    setVisibility(next.visibility);
    setLeaderboardOptIn(next.leaderboard_opt_in);
  }

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(async () => {
      try {
        const res = await getMyMemberProfile({ signal: controller.signal });
        if (controller.signal.aborted) return;
        applySettingsToForm(normalizeSettings(res, userId));
        setLoadError(null);
      } catch (err) {
        if (controller.signal.aborted) return;
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      }
    });
    return () => controller.abort();
  }, [userId]);

  useEffect(() => {
    if (!copied) return undefined;
    const timer = window.setTimeout(() => setCopied(false), 2500);
    return () => window.clearTimeout(timer);
  }, [copied]);

  async function handleCopyUrl() {
    const fullUrl =
      typeof window !== 'undefined'
        ? `${window.location.origin}${settings.public_url}`
        : settings.public_url;
    if (!navigator?.clipboard?.writeText) return;
    try {
      await navigator.clipboard.writeText(fullUrl);
      setCopied(true);
    } catch {
      // Ignore clipboard failures quietly.
    }
  }

  function handleImportFromLegacy() {
    const suggestion = settings.legacy_import_suggestion;
    if (!suggestion) return;
    if (!memberBio.trim() && suggestion.bio) {
      setMemberBio(suggestion.bio.slice(0, 1000));
    }
    if (interestTags.length === 0 && suggestion.technical_interests.length > 0) {
      setInterestTags(suggestion.technical_interests.slice(0, 10));
    }
    if (expertiseTags.length === 0 && suggestion.expertise.length > 0) {
      setExpertiseTags(suggestion.expertise.slice(0, 8));
    }
    setSaveMessage('Imported draft fields from your Speaker & Account profile. Save to persist.');
    setSaveError(null);
  }

  async function handleSave(event: FormEvent) {
    event.preventDefault();
    setSaveError(null);
    setFieldErrors({});
    setSaveMessage(null);

    if (memberBio.trim().length > 1000) {
      setFieldErrors({ member_bio: 'Member bio must be at most 1000 characters long.' });
      return;
    }

    setSaving(true);
    try {
      const updated = await updateMyMemberProfile({
        public_profile_enabled: publicEnabled,
        member_bio: memberBio.trim() ? memberBio.trim() : null,
        interest_tags: interestTags,
        expertise_tags: expertiseTags,
        visibility,
        ...(leaderboardChanged ? { leaderboard_opt_in: leaderboardOptIn } : {}),
      });
      applySettingsToForm(normalizeSettings(updated, userId));
      setSaveMessage(
        updated.public_profile_enabled
          ? 'Community profile settings saved and published.'
          : 'Community profile settings saved (profile remains private).',
      );
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setSaveError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  }

  const suggestion = settings.legacy_import_suggestion;
  const canImportSuggestion = Boolean(
    suggestion &&
      ((!memberBio.trim() && suggestion.bio) ||
        (interestTags.length === 0 && suggestion.technical_interests.length > 0) ||
        (expertiseTags.length === 0 && suggestion.expertise.length > 0)),
  );

  return (
    <section id="member-profile" aria-labelledby="member-profile-heading">
      <Card>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h2 id="member-profile-heading" className="section-title m-0">
                Community membership profile
              </h2>
              <Badge tone={publicEnabled ? 'ink' : 'neutral'}>
                {publicEnabled ? 'Public' : 'Private'}
              </Badge>
            </div>
            <p className="mt-1 mb-0 text-sm text-text-muted">
              Choose whether to publish an opt-in profile at{' '}
              <code className="font-mono text-text-strong">{settings.public_url}</code>. Emails,
              Facebook links, school names, and private recaps are never shared.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button asChild variant="secondary" size="sm">
              <Link to={settings.public_url}>
                <ExternalLink size={14} aria-hidden="true" />
                <span>{settings.public_profile_enabled ? 'View public profile' : 'Preview profile'}</span>
              </Link>
            </Button>
            {settings.public_profile_enabled ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => {
                  void handleCopyUrl();
                }}
              >
                {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
                <span>{copied ? 'Copied' : 'Copy URL'}</span>
              </Button>
            ) : null}
          </div>
        </div>

        {loadError ? (
          <div className="mt-4">
            <Alert tone="destructive">{loadError}</Alert>
          </div>
        ) : null}

        <form className="mt-4 flex flex-col gap-5" onSubmit={handleSave} noValidate>
          <div className="member-switch-row">
            <div>
              <label
                htmlFor="member-profile-public-toggle"
                className="text-sm font-medium text-text-strong"
              >
                Make my community profile public
              </label>
              <p className="m-0 text-xs text-text-muted">
                Disabled by default. Turning this off hides your profile immediately with HTTP 404.
              </p>
            </div>
            <span className="member-switch-control">
              <input
                id="member-profile-public-toggle"
                type="checkbox"
                role="switch"
                checked={publicEnabled}
                disabled={loading || saving || saveBlocked}
                className="member-switch-input"
                onChange={(e) => {
                  setPublicEnabled(e.target.checked);
                  setSaveMessage(null);
                }}
              />
            </span>
          </div>

          {settings.leaderboard_available ? (
            <div className="member-switch-row">
              <div>
                <label
                  htmlFor="member-leaderboard-toggle"
                  className="text-sm font-medium text-text-strong"
                >
                  Show me on the community leaderboard
                </label>
                <p id="member-leaderboard-consent" className="m-0 text-xs text-text-muted">
                  Off by default. When on, your name, avatar, total points, rank, events contributed,
                  points breakdown and contribution history (event titles, topic titles and activity
                  types) become public, even if you hide attendance or speaking history below. Q&amp;A
                  question text is never shown. Making your profile private hides you at once and keeps
                  this choice, so turning the profile back on lists you again.
                </p>
                {!publicEnabled ? (
                  <p id="member-leaderboard-hint" className="m-0 mt-1 text-xs text-text-muted">
                    Hidden while your profile is private
                  </p>
                ) : null}
              </div>
              <span className="member-switch-control">
                <input
                  id="member-leaderboard-toggle"
                  type="checkbox"
                  role="switch"
                  checked={shownLeaderboardOptIn}
                  aria-describedby={
                    publicEnabled
                      ? 'member-leaderboard-consent'
                      : 'member-leaderboard-hint member-leaderboard-consent'
                  }
                  disabled={loading || saving || saveBlocked || !publicEnabled}
                  className="member-switch-input"
                  onChange={(e) => {
                    setLeaderboardOptIn(e.target.checked);
                    setSaveMessage(null);
                  }}
                />
              </span>
            </div>
          ) : null}

          {canImportSuggestion ? (
            <Alert
              tone="info"
              title="Prefill from your Speaker & Account profile"
              action={
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={saving || saveBlocked}
                  onClick={handleImportFromLegacy}
                >
                  <Sparkles size={14} aria-hidden="true" />
                  <span>Import from Speaker Profile &amp; Account</span>
                </Button>
              }
            >
              We found your existing bio, technical interests, or speaker expertise. Import them
              into your community profile draft without altering your existing settings.
            </Alert>
          ) : null}

          <TextareaField
            id="member-bio-input"
            label="Member bio"
            rows={4}
            maxLength={1000}
            value={memberBio}
            disabled={loading || saving || saveBlocked}
            error={fieldErrors.member_bio}
            hint={`${memberBio.length} / 1000 characters · Introduce what you build and enjoy discussing with peers.`}
            persistentHint
            onChange={(e) => {
              setMemberBio(e.target.value);
              setSaveMessage(null);
            }}
          />

          <TagMultiSelect
            id="member-interest-tags"
            label="Community interests"
            value={interestTags}
            onChange={(next) => {
              setInterestTags(next);
              setSaveMessage(null);
            }}
            suggestions={tagSuggestions}
            maxTags={10}
            disabled={loading || saving || saveBlocked}
            error={fieldErrors.interest_tags}
            hint="Select up to 10 cloud, community, or technical interest tags."
          />

          <TagMultiSelect
            id="member-expertise-tags"
            label="Areas of expertise"
            value={expertiseTags}
            onChange={(next) => {
              setExpertiseTags(next);
              setSaveMessage(null);
            }}
            suggestions={tagSuggestions}
            maxTags={8}
            disabled={loading || saving || saveBlocked}
            error={fieldErrors.expertise_tags}
            hint="Select up to 8 topics where you can mentor, review, or help peers."
            placeholder="Add an expertise tag (e.g. kubernetes, aws-cdk)"
          />

          <fieldset className="m-0 border-0 p-0">
            <legend className="mb-2 text-sm font-medium text-text-strong">
              Visible profile sections
            </legend>
            <div className="flex flex-col gap-2">
              {VISIBILITY_TOGGLES.map((item) => {
                const inputId = `member-vis-${item.key}`;
                return (
                  <div key={item.key} className="member-switch-row">
                    <div>
                      <label htmlFor={inputId} className="text-sm font-medium text-text-strong">
                        {item.label}
                      </label>
                      <p className="m-0 text-xs text-text-muted">{item.description}</p>
                    </div>
                    <span className="member-switch-control">
                      <input
                        id={inputId}
                        type="checkbox"
                        role="switch"
                        checked={visibility[item.key]}
                        disabled={loading || saving || saveBlocked}
                        className="member-switch-input"
                        onChange={(e) => {
                          setVisibility((prev) => ({
                            ...prev,
                            [item.key]: e.target.checked,
                          }));
                          setSaveMessage(null);
                        }}
                      />
                    </span>
                  </div>
                );
              })}
            </div>
          </fieldset>

          {saveError ? <Alert tone="destructive">{saveError}</Alert> : null}
          {saveMessage ? <Alert tone="success">{saveMessage}</Alert> : null}

          <div className="flex flex-wrap items-center justify-between gap-3">
            <Button type="submit" loading={saving} disabled={loading || saveBlocked}>
              Save community profile
            </Button>
            <span role="status" className="text-sm text-text-muted">
              {dirty ? 'Unsaved community profile changes' : ''}
            </span>
          </div>
        </form>
      </Card>
    </section>
  );
}
