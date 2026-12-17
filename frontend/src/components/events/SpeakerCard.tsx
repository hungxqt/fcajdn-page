import { profileLinkHref } from '../../lib/profileLinks';
import { ExternalLink } from 'lucide-react';
import { Link } from 'react-router-dom';
import { PublicSpeakerAvatar } from '../speakers/PublicSpeakerAvatar';
import { Card } from '../ui/Card';
import { toSafeHttpsHref } from '../../lib/validation';
import type { PublicSpeakerView } from '../../types/api';

export function SpeakerCard({ speaker }: { speaker: PublicSpeakerView }) {
  const socialLinks = [
    { key: 'github', label: 'GitHub', href: toSafeHttpsHref(speaker.github_url) },
    { key: 'linkedin', label: 'LinkedIn', href: profileLinkHref('linkedin', speaker.linkedin_url) },
    { key: 'website', label: 'Website', href: toSafeHttpsHref(speaker.website_url) },
  ].filter((link): link is { key: string; label: string; href: string } => Boolean(link.href));

  return (
    <Card compact className="ui-flex ui-items-start ui-gap-4" data-slot="speaker-card">
      <PublicSpeakerAvatar name={speaker.name} avatarUrl={speaker.avatar_url} size="md" />
      <div className="min-w-0 flex-1">
        <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
          <h3 className="ui-m-0 break-words text-base font-semibold text-text-strong">
            {speaker.has_portfolio ? (
              <Link
                to={`/speakers/${encodeURIComponent(speaker.id)}`}
                className="text-text-strong no-underline hover:underline"
              >
                {speaker.name}
              </Link>
            ) : (
              speaker.name
            )}
          </h3>
          {speaker.has_portfolio ? (
            <Link
              to={`/speakers/${encodeURIComponent(speaker.id)}`}
              className="text-xs font-medium text-text-muted underline underline-offset-4 hover:text-text-strong"
            >
              View portfolio
            </Link>
          ) : null}
        </div>
        {speaker.headline ? (
          <p className="ui-mt-1 ui-m-0 break-words text-xs font-medium text-text-muted">
            {speaker.headline}
          </p>
        ) : null}
        <p className="ui-mt-2 ui-m-0 whitespace-pre-wrap break-words text-sm text-text-muted">
          {speaker.bio || 'Speaker information will be announced soon.'}
        </p>
        {socialLinks.length > 0 ? (
          <div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            {socialLinks.map((link) => (
              <a
                key={link.key}
                href={link.href}
                target="_blank"
                rel="noopener noreferrer"
                className="ui-inline-flex ui-items-center ui-gap-1 rounded-full border border-solid border-border-hairline bg-surface-base px-2.5 py-0.5 text-xs font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
              >
                <span>{link.label}</span>
                <ExternalLink className="size-3" aria-hidden="true" />
              </a>
            ))}
          </div>
        ) : null}
      </div>
    </Card>
  );
}
