import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { SponsorLogoImage } from './SponsorLogoImage';

describe('SponsorLogoImage', () => {
  it('renders an explicit alt attribute and lazy WebP image inside a monochrome light container', () => {
    const { container } = render(
      <SponsorLogoImage
        name="Acme Cloud"
        logoUrl="/api/v1/sponsors/s-1/logo/l-1"
        logoWidth={240}
        logoHeight={120}
      />,
    );

    const img = screen.getByRole('img', { name: 'Acme Cloud logo' });
    expect(img).toHaveAttribute('src', '/api/v1/sponsors/s-1/logo/l-1');
    expect(img).toHaveAttribute('loading', 'lazy');
    expect(img).toHaveAttribute('decoding', 'async');
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('falls back to sponsor initials when logoUrl is missing or image fails to load', () => {
    const { rerender } = render(
      <SponsorLogoImage name="Da Nang Tech" logoUrl={null} />,
    );
    expect(screen.getByLabelText('Da Nang Tech emblem')).toHaveTextContent('DN');

    rerender(
      <SponsorLogoImage
        name="Da Nang Tech"
        logoUrl="/api/v1/sponsors/s-1/logo/broken"
      />,
    );
    const img = screen.getByRole('img', { name: 'Da Nang Tech logo' });
    fireEvent.error(img);
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Da Nang Tech emblem')).toHaveTextContent('DN');
  });

  it('supports decorative mode for links that already show visible sponsor text', () => {
    const { container } = render(
      <SponsorLogoImage
        name="VNG Cloud"
        logoUrl="/api/v1/sponsors/s-2/logo/l-2"
        decorative
      />,
    );
    const img = container.querySelector('img');
    expect(img).not.toBeNull();
    expect(img).toHaveAttribute('alt', '');
    expect(img).toHaveAttribute('aria-hidden', 'true');
  });
});
