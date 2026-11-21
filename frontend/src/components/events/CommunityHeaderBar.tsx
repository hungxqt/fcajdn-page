import { Link } from 'react-router-dom';
import { ArrowRight } from 'lucide-react';
import { Button } from '@/components/ui/Button';

export function CommunityHeaderBar() {
  return (
    <header className="border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
      <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
        First Cloud AI Journey · Đà Nẵng
      </p>
      <h1 className="ui-m-0 ui-mt-4 max-w-(--layout-reading-max) text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing)">
        Sự kiện cho cộng đồng AWS, Cloud và AI tại Đà Nẵng
      </h1>
      <div className="grid grid-cols-1 ui-gap-4 pt-6 sm:grid-cols-4">
        <p className="ui-m-0 max-w-(--layout-reading-max) text-base leading-body-md text-text-muted text-pretty sm:col-span-3">
          Gặp gỡ người cùng học, chia sẻ kinh nghiệm thực tế và theo dõi những chủ đề mới trong cộng đồng.
        </p>
        <Button asChild size="lg" className="sm:col-span-1">
          <Link to="/events">
            <span className="ui-flex ui-items-center ui-gap-2 whitespace-nowrap text-text-inverse" data-slot="button-label">
              Xem lịch sự kiện
              <ArrowRight className="size-ext-16 text-text-inverse" aria-hidden="true" />
            </span>
          </Link>
        </Button>
      </div>
    </header>
  );
}
