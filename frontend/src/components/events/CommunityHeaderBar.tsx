import { Link } from 'react-router-dom';
import { ArrowRight } from 'lucide-react';
import { Button } from '@/components/ui/Button';

export function CommunityHeaderBar() {
  return (
    <header className="border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
      <p className="m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
        First Cloud AI Journey · Đà Nẵng
      </p>
      <h1 className="mt-4 mb-0 max-w-(--layout-reading-max) text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing) lg:text-7xl lg:leading-(--typography-display-xl-line-height) lg:tracking-(--typography-display-xl-letter-spacing)">
        Sự kiện cho cộng đồng AWS, Cloud và AI tại Đà Nẵng
      </h1>
      <div className="mt-6 grid grid-cols-1 gap-4 sm:grid-cols-4 sm:items-center">
        <p className="m-0 max-w-(--layout-reading-max) text-base leading-body-md text-text-muted text-pretty sm:col-span-3">
          Gặp gỡ người cùng học, chia sẻ kinh nghiệm thực tế và theo dõi những chủ đề mới trong cộng đồng.
        </p>
        <Button asChild size="lg" className="sm:col-span-1">
          <Link to="/events">
            Xem lịch sự kiện
            <ArrowRight className="size-ext-16" aria-hidden="true" />
          </Link>
        </Button>
      </div>
    </header>
  );
}
