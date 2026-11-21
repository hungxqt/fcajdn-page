import { Link } from 'react-router-dom';
import { ArrowRight } from 'lucide-react';
import { Button } from '@/components/ui/Button';

export function CommunityHeaderBar() {
  return (
    <header className="border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
      <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
        First Cloud AI Journey · Da Nang
      </p>
      <h1 className="ui-m-0 ui-mt-4 max-w-(--layout-reading-max) text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing)">
        Events for the AWS, Cloud, and AI community in Da Nang
      </h1>
      <div className="grid grid-cols-1 ui-gap-4 pt-6 sm:grid-cols-4">
        <p className="ui-m-0 max-w-(--layout-reading-max) text-base leading-body-md text-text-muted text-pretty sm:col-span-3">
          Meet fellow learners, share practical experience, and explore new topics with the community.
        </p>
        <Button asChild size="lg" className="sm:col-span-1">
          <Link to="/events">
            <span className="ui-flex ui-items-center ui-gap-2 whitespace-nowrap text-text-inverse" data-slot="button-label">
              View event schedule
              <ArrowRight className="size-ext-16 text-text-inverse" aria-hidden="true" />
            </span>
          </Link>
        </Button>
      </div>
    </header>
  );
}
