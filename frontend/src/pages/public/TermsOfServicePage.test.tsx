import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { expect, it } from 'vitest';
import { TermsOfServicePage } from './TermsOfServicePage';

it('explains how organizers can fill seats that become available', () => {
  render(<MemoryRouter><TermsOfServicePage /></MemoryRouter>);

  expect(screen.getByText(/organizers may review pending applications when seats free up/i)).toBeInTheDocument();
  expect(screen.queryByText(/waitlisted/i)).not.toBeInTheDocument();
});
