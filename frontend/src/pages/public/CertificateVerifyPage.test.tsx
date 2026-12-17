import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { SiteFooter } from '../../components/layout/SiteFooter';
import { CertificateVerifyPage } from './CertificateVerifyPage';

const VERIFIED = {
  certificate_code: 'FCAJ-7K9M-2P4Q-8R3T-5VWX',
  role_kind: 'attendee',
  recipient_name: 'An Tran',
  event_id: 'ev-1',
  event_title: 'Serverless Workshop',
  event_starts_at: '2026-12-12T02:00:00Z',
  event_ends_at: '2026-12-12T05:00:00Z',
  event_timezone: 'Asia/Ho_Chi_Minh',
  topic_title: null,
  issued_at: '2026-12-12T06:00:00Z',
};

function renderVerify(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/certificates" element={<CertificateVerifyPage />} />
        <Route path="/certificates/:certificateCode" element={<CertificateVerifyPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('CertificateVerifyPage', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('asks for a code on /certificates and opens the result for it', async () => {
    const requested: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requested.push(url);
      return Response.json(VERIFIED);
    });

    renderVerify('/certificates');
    expect(screen.getByRole('heading', { level: 1, name: 'Verify a certificate' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Verify certificate' }));
    expect(screen.getByRole('alert')).toHaveTextContent('Enter a certificate code.');
    expect(screen.getByLabelText('Certificate code')).toHaveAttribute('aria-invalid', 'true');
    expect(requested).toHaveLength(0);

    fireEvent.change(screen.getByLabelText('Certificate code'), { target: { value: '  FCAJ-7K9M-2P4Q-8R3T-5VWX ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Verify certificate' }));

    expect(await screen.findByText('Verified certificate')).toBeInTheDocument();
    expect(screen.getByText('An Tran')).toBeInTheDocument();
    expect(requested).toEqual(['/api/v1/certificates/FCAJ-7K9M-2P4Q-8R3T-5VWX']);
    expect(screen.getByRole('link', { name: 'Verify another certificate' })).toHaveAttribute('href', '/certificates');
  });

  it('reports an unknown or withdrawn code without revealing why', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      Response.json({ error: 'not_found', description: 'Not found' }, { status: 404 }),
    );

    renderVerify('/certificates/FCAJ-0000-0000-0000-0000');

    expect(await screen.findByText('Certificate not found')).toBeInTheDocument();
    expect(screen.getByText(/No valid certificate matches this code/i)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Try another code' })).toHaveAttribute('href', '/certificates');
    expect(screen.queryByText('An Tran')).not.toBeInTheDocument();
  });

  it('is linked from the site footer', () => {
    render(
      <MemoryRouter>
        <SiteFooter />
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Verify certificate' })).toHaveAttribute('href', '/certificates');
  });
});
