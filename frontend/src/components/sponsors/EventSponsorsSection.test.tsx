import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { EventSponsorsSection } from './EventSponsorsSection';
import type { EventSponsorPublicView } from '../../types/api';

function makeItem(overrides: Partial<EventSponsorPublicView> = {}): EventSponsorPublicView {
  return {
    id: 'att-1',
    tier: 'gold',
    display_order: 0,
    custom_note: null,
    promo_url: null,
    promo_label: null,
    sponsor: {
      id: 'sp-1',
      name: 'Gold Sponsor',
      description: 'Supports cloud engineering.',
      website_url: 'https://gold.example.com',
      promo_url: null,
      promo_label: null,
      logo_url: '/api/v1/sponsors/sp-1/logo/l-1',
      logo_width: 240,
      logo_height: 80,
    },
    ...overrides,
  };
}

describe('EventSponsorsSection', () => {
  it('renders nothing when there are no visible event sponsors', () => {
    const { container } = render(
      <EventSponsorsSection eventId="ev-1" initialItems={[]} />,
    );
    expect(container.firstChild).toBeNull();
  });

  it('groups sponsors in canonical tier order and enforces safe https links without inline styles', () => {
    const items: EventSponsorPublicView[] = [
      makeItem({
        id: 'att-gold',
        tier: 'gold',
        promo_url: 'https://gold.example.com/credits',
        promo_label: 'Claim $50 credits',
        sponsor: {
          id: 'sp-gold',
          name: 'Beta Gold',
          description: 'Cloud supporter',
          website_url: 'https://beta.example.com',
          promo_url: null,
          promo_label: null,
          logo_url: null,
          logo_width: null,
          logo_height: null,
        },
      }),
      makeItem({
        id: 'att-plat',
        tier: 'platinum',
        custom_note: 'Keynote host',
        sponsor: {
          id: 'sp-plat',
          name: 'Alpha Platinum',
          description: null,
          website_url: 'javascript:alert(1)',
          promo_url: null,
          promo_label: null,
          logo_url: '/api/v1/sponsors/sp-plat/logo/l-p',
          logo_width: 300,
          logo_height: 100,
        },
      }),
    ];

    const { container } = render(
      <EventSponsorsSection eventId="ev-1" initialItems={items} />,
    );

    const headings = screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent);
    expect(headings).toEqual(['Platinum Sponsors', 'Gold Sponsors']);
    expect(screen.getByText('Keynote host')).toBeInTheDocument();

    // Unsafe website_url renders plain text, not an interactive link.
    expect(screen.queryByRole('link', { name: /Alpha Platinum/i })).not.toBeInTheDocument();
    expect(screen.getByText('Alpha Platinum')).toBeInTheDocument();

    const promoLink = screen.getByRole('link', { name: /Claim \$50 credits/i });
    expect(promoLink).toHaveAttribute('href', 'https://gold.example.com/credits');
    expect(promoLink).toHaveAttribute('rel', 'noopener noreferrer');

    expect(container.querySelector('[style]')).toBeNull();
  });

  it('renders compact Supported by band in recap mode', () => {
    const { container } = render(
      <EventSponsorsSection
        eventId="ev-1"
        variant="recap"
        initialItems={[makeItem()]}
      />,
    );

    expect(screen.getByRole('heading', { name: 'Supported by' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Gold Sponsor/i })).toHaveAttribute(
      'href',
      'https://gold.example.com/',
    );
    expect(container.querySelector('[style]')).toBeNull();
  });
});
