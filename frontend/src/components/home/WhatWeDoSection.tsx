import type { LucideIcon } from 'lucide-react';
import { CalendarDays, GraduationCap, Trophy, Wrench } from 'lucide-react';

const activities: Array<{ icon: LucideIcon; title: string; text: string }> = [
  { icon: CalendarDays, title: 'Saturday meetups', text: 'Short talks and open discussion on AWS, cloud and AI, every Saturday' },
  { icon: Wrench, title: 'Hands-on workshops', text: 'Build something real on AWS with step-by-step labs you can repeat at home' },
  { icon: GraduationCap, title: 'Certification study', text: 'Study groups and guides for AWS certifications, from Cloud Practitioner up' },
  { icon: Trophy, title: 'Community days & Buildrathon', text: 'Join FCAJ Community Days and team up to build real products in Buildrathon' },
];

// National FCAJ figures (owner chose option A): source https://www.pvpwork.com/docs/fcaj-program-en.pdf (FCAJ Bootcamp 2026).
const figures: Array<{ value: string; label: string }> = [
  { value: '50,000+', label: 'community members across Vietnam' },
  { value: '30+', label: 'partner universities' },
  { value: '12 weeks', label: 'hands-on cloud internship' },
];

/** Full-bleed black band: what the community does, then FCAJ national figures. */
export function WhatWeDoSection() {
  return (
    <section aria-labelledby="what-we-do-title" className="home-dark-band" data-slot="what-we-do">
      <div className="home-dark-band-inner ui-flex ui-flex-col ui-gap-6">
        <div className="grid grid-cols-1 ui-gap-4 lg:grid-cols-12">
          <div className="ui-flex ui-flex-col ui-gap-3 lg:col-span-7">
            <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-inverse">What we do</p>
            <h2 id="what-we-do-title" className="ui-m-0 text-balance text-3xl font-semibold leading-heading tracking-heading text-text-inverse md:text-5xl">
              Learn cloud and AI by building, every week
            </h2>
          </div>
          <p className="ui-m-0 self-end text-base leading-body-md text-text-inverse lg:col-span-5">
            FCAJ Da Nang is part of AWS First Cloud AI Journey. We meet, build and learn together, from your first AWS account to production-ready projects
          </p>
        </div>

        <ol className="ui-m-0 grid grid-cols-1 ui-gap-6 p-0 pt-4 sm:grid-cols-2 lg:grid-cols-4">
          {activities.map(({ icon: Icon, title, text }, index) => (
            <li key={title} className="home-activity list-none ui-flex ui-flex-col ui-gap-3 pt-5">
              <span className="ui-flex ui-items-center ui-justify-between">
                <span className="font-mono text-sm font-medium text-text-inverse tabular-nums">{String(index + 1).padStart(2, '0')}</span>
                <Icon className="size-6 text-text-inverse" aria-hidden="true" />
              </span>
              <h3 className="ui-m-0 text-xl font-semibold leading-heading tracking-heading text-text-inverse">{title}</h3>
              <p className="ui-m-0 text-sm leading-body-md text-text-inverse">{text}</p>
            </li>
          ))}
        </ol>

        <ul className="ui-m-0 grid grid-cols-1 ui-gap-4 p-0 pt-6 sm:grid-cols-3" aria-label="FCAJ by the numbers" data-slot="community-numbers">
          {figures.map((figure) => (
            <li key={figure.label} className="list-none ui-flex ui-flex-col ui-gap-1 rounded-md border border-solid border-glass-dark-border p-5">
              <span className="text-4xl font-semibold leading-heading tracking-heading text-text-inverse tabular-nums md:text-5xl">{figure.value}</span>
              <span className="text-sm text-text-inverse">{figure.label}</span>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
