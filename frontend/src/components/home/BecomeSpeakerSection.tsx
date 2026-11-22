import { useState } from 'react';
import type { LucideIcon } from 'lucide-react';
import { BadgeCheck, MessageSquare, Mic2, Users } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';

const benefits: Array<{ icon: LucideIcon; title: string; text: string }> = [
  { icon: Mic2, title: 'Stage time', text: 'Present your project or lessons learned to local cloud builders' },
  { icon: MessageSquare, title: 'Real feedback', text: 'Attendees rate your session and leave comments you can learn from' },
  { icon: BadgeCheck, title: 'Speaker profile', text: 'Your name and talk appear on the agenda, and your slides stay on the event page' },
  { icon: Users, title: 'Wider network', text: 'Meet engineers and students working with AWS in Da Nang' },
];

/**
 * Speaker benefits. One card is active at a time (the first by default): it zooms and reveals its description.
 * Hover, keyboard focus or tap moves the active card. Descriptions stay in the DOM for screen readers.
 */
export function BecomeSpeakerSection({ cfpEvent }: { cfpEvent?: EventSummaryView }) {
  const [active, setActive] = useState(0);

  return (
    <section aria-labelledby="become-speaker-title" className="ui-flex ui-flex-col ui-gap-6 pt-6 md:pt-8" data-slot="become-speaker">
      <div className="ui-flex ui-flex-col ui-gap-2">
        <p className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
          <Mic2 className="size-ext-16 shrink-0" aria-hidden="true" /> {cfpEvent ? 'Call for talks open' : 'Speak at FCAJ'}
        </p>
        <h2 id="become-speaker-title" className="ui-m-0 text-balance text-3xl font-semibold leading-heading tracking-heading text-text-strong md:text-5xl">
          Become a speaker
        </h2>
      </div>

      <ul className="ui-m-0 grid grid-cols-1 ui-gap-4 p-0 py-3 sm:grid-cols-2 lg:grid-cols-4" aria-label="What you get as a speaker">
        {benefits.map(({ icon: Icon, title, text }, index) => (
          <li
            key={title}
            tabIndex={0}
            data-active={active === index ? 'true' : 'false'}
            onMouseEnter={() => setActive(index)}
            onFocus={() => setActive(index)}
            onClick={() => setActive(index)}
            className="speaker-benefit list-none ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card outline-hidden focus-visible:shadow-focus"
          >
            <span className="ui-flex ui-items-center ui-justify-center size-ext-64 rounded-md bg-surface-inverse text-text-inverse" aria-hidden="true">
              <Icon className="size-8" />
            </span>
            <h3 className="ui-m-0 whitespace-nowrap text-2xl font-semibold leading-heading tracking-heading text-text-strong lg:text-xl">{title}</h3>
            <div className="speaker-benefit-reveal">
              <p className="ui-m-0 text-base leading-body-md text-text-muted">{text}</p>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
