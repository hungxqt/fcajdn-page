import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { CommunityPartnersSection } from './CommunityPartnersSection';
import type { CommunityPartnerView } from '../../types/api';

describe('CommunityPartnersSection', () => {
  it('hides cleanly when empty', () => {
    const { container } = render(<CommunityPartnersSection initialPartners={[]} />);
    expect(container.firstChild).toBeNull();
  });

  it('renders community partners with tier badges, safe https links, and zero inline styles', () => {
    const partners: CommunityPartnerView[] = [
      {
        id: 'cp-1',
        name: 'Da Nang Dev Hub',
        description: 'Hosts local community nights.',
        website_url: 'https://devhub.example.com',
        promo_url: 'https://devhub.example.com/join',
        promo_label: 'Join workspace',
        logo_url: '/api/v1/sponsors/cp-1/logo/l-1',
        logo_width: 200,
        logo_height: 100,
        community_partner_tier: 'principal',
        community_display_order: 1,
      },
      {
        id: 'cp-2',
        name: 'Ecosystem Ally',
        description: null,
        website_url: 'http://insecure.example.com',
        promo_url: null,
        promo_label: null,
        logo_url: null,
        logo_width: null,
        logo_height: null,
        community_partner_tier: 'ecosystem',
        community_display_order: 2,
      },
    ];

    const { container } = render(
      <CommunityPartnersSection initialPartners={partners} />,
    );

    expect(screen.getByRole('heading', { name: 'Community Partners' })).toBeInTheDocument();
    expect(screen.getByText('Principal Partner')).toBeInTheDocument();
    expect(screen.getByText('Ecosystem Partner')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Da Nang Dev Hub/i })).toHaveAttribute(
      'rel',
      'noopener noreferrer',
    );
    expect(screen.getByRole('link', { name: /Join workspace/i })).toHaveAttribute(
      'href',
      'https://devhub.example.com/join',
    );
    expect(screen.queryByRole('link', { name: /Ecosystem Ally/i })).not.toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });
});
