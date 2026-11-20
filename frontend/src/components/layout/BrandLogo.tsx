import { Link } from 'react-router-dom';
import { cn } from '@/lib/utils';

interface BrandLogoProps {
  className?: string;
}

export function BrandLogo({ className }: BrandLogoProps) {
  return (
    <Link
      to="/"
      aria-label="FCAJ Đà Nẵng - Trang chủ"
      className={cn(
        'inline-flex min-w-0 shrink items-center rounded-md text-text-strong outline-none transition-colors duration-instant hover:text-text-default focus-visible:shadow-focus active:text-text-muted motion-reduce:transition-none',
        className,
      )}
    >
      <img
        src="/brand/fcaj-danang-logo.svg"
        alt=""
        aria-hidden="true"
        className="shell-brand-logo block max-w-full shrink object-contain object-left"
      />
    </Link>
  );
}
