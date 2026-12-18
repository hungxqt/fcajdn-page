import { profileLinkHref } from '../../lib/profileLinks';
import { ExternalLink } from 'lucide-react';
import { Link } from 'react-router-dom';
import { PublicSpeakerAvatar } from '../speakers/PublicSpeakerAvatar';
import { toSafeHttpsHref } from '../../lib/validation';
import type { PublicSpeakerView } from '../../types/api';

/** One speaker in the event's speaker list: avatar, name, headline, bio and links, no container. */
export function SpeakerCard({ speaker }: { speaker: PublicSpeakerView }) {
  const socialLinks = [
    { key: 'github', label: 'GitHub', href: toSafeHttpsHref(speaker.github_url) },
    { key: 'linkedin', label: 'LinkedIn', href: profileLinkHref('linkedin', speaker.linkedin_url) },
    { key: 'website', label: 'Website', href: toSafeHttpsHref(speaker.website_url) },
  ].filter((link): link is { key: string; label: string; href: string } => Boolean(link.href));
  const portfolioPath = `/speakers/${encodeURIComponent(speaker.id)}`;

  return (
    <li className="ui-flex ui-items-start ui-gap-4" data-slot="speaker-card">
      <PublicSpeakerAvatar name={speaker.name} avatarUrl={speaker.avatar_url} size="md" />
      <div className="min-w-0 flex-1 ui-flex ui-flex-col ui-gap-1">
        <h3 className="ui-m-0 break-words text-base font-semibold text-text-strong">
          {speaker.has_portfolio ? (
            <Link to={portfolioPath} className="text-text-strong no-underline hover:underline">
              {speaker.name}
            </Link>
          ) : (
            speaker.name
          )}
        </h3>
        {speaker.headline ? (
          <p className="ui-m-0 break-words text-sm font-medium text-text-muted">{speaker.headline}</p>
        ) : null}
        {speaker.bio ? (
          <p className="ui-m-0 whitespace-pre-wrap break-words text-sm text-text-muted">{speaker.bio}</p>
        ) : null}
        {socialLinks.length > 0 || speaker.has_portfolio ? (
          <div className="ui-mt-2 ui-flex ui-flex-wrap ui-items-center ui-gap-4 text-sm">
            {speaker.has_portfolio ? (
              <Link to={portfolioPath} className="font-medium text-text-strong underline underline-offset-4 hover:text-text-default">
                View portfolio
              </Link>
            ) : null}
            {socialLinks.map((link) => (
              <a
                key={link.key}
                href={link.href}
                target="_blank"
                rel="noopener noreferrer"
                className="ui-inline-flex ui-items-center ui-gap-1 font-medium text-text-strong underline underline-offset-4 hover:text-text-default"
              >
                {link.label}
                <ExternalLink className="size-3" aria-hidden="true" />
              </a>
            ))}
          </div>
        ) : null}
      </div>
    </li>
  );
}
