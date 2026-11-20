import { Link } from 'react-router-dom';
import { cn } from '@/lib/utils';

interface BrandLogoProps {
  className?: string;
}

export function BrandLogo({ className }: BrandLogoProps) {
  return (
    <Link
      to="/"
      aria-label="Trang chủ FCAJ"
      className={cn(
        'inline-flex min-w-0 shrink items-center rounded-md text-text-strong outline-hidden transition-colors duration-instant hover:text-text-default focus-visible:shadow-focus active:text-text-muted motion-reduce:transition-none',
        className,
      )}
    >
      <img
        src="/brand/fcaj-danang-logo.svg"
        alt="AWS First Cloud AI Journey Đà Nẵng"
        className="shell-brand-logo block max-w-full shrink object-contain object-left"
      />
    </Link>
  );
}
