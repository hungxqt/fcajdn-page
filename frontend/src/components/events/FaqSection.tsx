import type { FaqItem } from '@/content/faq';
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
} from '@/components/ui/shadcn/accordion';

const FACEBOOK_GROUP_URL = 'https://www.facebook.com/groups/1829595901579920';

/** Full-bleed black FAQ band, laid out like the What we do band: heading column left, accordion right. */
export function FaqSection({ items }: { items: FaqItem[] }) {
  if (items.length === 0) return null;
  return (
    <section id="faq" aria-labelledby="faq-title" className="theme-stage home-dark-band home-faq" data-slot="faq">
      <div className="home-dark-band-inner grid grid-cols-1 ui-gap-6 lg:grid-cols-12">
        <div className="ui-flex ui-flex-col ui-gap-3 lg:col-span-5">
          <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-inverse">FAQ</p>
          <h2 id="faq-title" className="ui-m-0 text-balance text-3xl font-semibold leading-heading tracking-heading text-text-inverse md:text-5xl">
            Frequently asked questions
          </h2>
          <p className="ui-m-0 text-base leading-body-md text-text-inverse">
            Can&apos;t find your answer? Ask us in the{' '}
            <a className="home-faq-link" href={FACEBOOK_GROUP_URL} target="_blank" rel="noopener noreferrer" data-slot="faq-facebook-link">
              FCAJ Da Nang Facebook group
              <span className="sr-only"> (opens in a new tab)</span>
            </a>
          </p>
        </div>
        <Accordion type="single" collapsible defaultValue="faq-0" className="lg:col-span-7">
          {items.map((item, index) => (
            <AccordionItem key={item.question} value={`faq-${index}`}>
              <AccordionTrigger>{item.question}</AccordionTrigger>
              <AccordionContent>{item.answer}</AccordionContent>
            </AccordionItem>
          ))}
        </Accordion>
      </div>
    </section>
  );
}
