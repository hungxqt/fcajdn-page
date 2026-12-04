import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import * as shareCardsLib from '../../lib/shareCards';
import { ShareCardDialog } from './ShareCardDialog';

const SPEAKER_PAYLOAD: shareCardsLib.ShareCardPayload = {
  type: 'speaker_certificate',
  certificateCode: 'FCAJ-SPK9-2233-4455-6677',
  recipientName: 'Nguyễn Minh Khoa',
  eventId: 'evt-100',
  eventTitle: 'AWS Architecture Day Đà Nẵng 2026',
  topicTitle: 'Scaling Multi-Region Workflows safely',
  eventStartsAt: '2026-11-15T01:00:00Z',
  eventEndsAt: '2026-11-15T05:00:00Z',
  verifyUrl: 'https://fcaj.danang/certificates/FCAJ-SPK9-2233-4455-6677',
};

describe('ShareCardDialog', () => {
  const originalCreateObjectUrl = URL.createObjectURL;
  const originalRevokeObjectUrl = URL.revokeObjectURL;
  let blobUrlSeq = 0;

  beforeEach(() => {
    blobUrlSeq = 0;
    URL.createObjectURL = vi.fn(() => `blob:test-share-${++blobUrlSeq}`);
    URL.revokeObjectURL = vi.fn();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    URL.createObjectURL = originalCreateObjectUrl;
    URL.revokeObjectURL = originalRevokeObjectUrl;
  });

  it('renders live preview, updates ratio & field visibility, copies caption safely, and downloads PNG', async () => {
    const renderSpy = vi
      .spyOn(shareCardsLib, 'renderShareCardToBlob')
      .mockResolvedValue(new Blob(['png'], { type: 'image/png' }));

    const writeTextMock = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: writeTextMock },
      configurable: true,
    });

    const onClose = vi.fn();
    const { container } = render(
      <ShareCardDialog open onClose={onClose} payload={SPEAKER_PAYLOAD} />,
    );

    // Zero inline style attributes for strict CSP compliance.
    expect(container.querySelectorAll('[style]')).toHaveLength(0);

    // Wait for initial 80ms debounced PNG preview render.
    const previewImg = await screen.findByRole('img', {
      name: /share card preview/i,
    });
    expect(previewImg.getAttribute('src')).toBe('blob:test-share-1');
    expect(renderSpy).toHaveBeenCalledTimes(1);

    // LinkedIn and Facebook anchors use encoded public verification URL.
    const linkedInLink = screen.getByRole('link', { name: /share on linkedin/i });
    expect(linkedInLink).toHaveAttribute('target', '_blank');
    expect(linkedInLink).toHaveAttribute('rel', 'noopener noreferrer');
    expect(linkedInLink.getAttribute('href')).toContain(
      encodeURIComponent(SPEAKER_PAYLOAD.verifyUrl),
    );

    const facebookLink = screen.getByRole('link', { name: /share on facebook/i });
    expect(facebookLink.getAttribute('href')).toContain(
      encodeURIComponent(SPEAKER_PAYLOAD.verifyUrl),
    );

    // Toggle Square aspect ratio radio.
    const squareRadio = screen.getByRole('radio', { name: /square \(1080×1080\)/i });
    fireEvent.click(squareRadio);
    expect(squareRadio).toHaveAttribute('aria-checked', 'true');

    await waitFor(() => {
      expect(renderSpy).toHaveBeenLastCalledWith(
        SPEAKER_PAYLOAD,
        expect.objectContaining({ format: 'square' }),
        expect.anything(),
      );
    });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test-share-1');

    // Toggle recipient name off -> updates render options.
    const recipientCheckbox = screen.getByLabelText(/show recipient name/i);
    fireEvent.click(recipientCheckbox);
    await waitFor(() => {
      expect(renderSpy).toHaveBeenLastCalledWith(
        SPEAKER_PAYLOAD,
        expect.objectContaining({
          visibility: expect.objectContaining({ showRecipientName: false }),
        }),
        expect.anything(),
      );
    });

    // Copy caption stays enabled (not disabled) and announces externally via role="status".
    const copyBtn = screen.getByRole('button', { name: /copy caption/i });
    await act(async () => {
      fireEvent.click(copyBtn);
    });
    expect(writeTextMock).toHaveBeenCalledTimes(1);
    const liveStatus = screen.getByRole('status');
    expect(liveStatus).toHaveTextContent(/caption copied to clipboard/i);
    expect(screen.getByRole('button', { name: /copied caption/i })).toBeEnabled();

    // Download PNG creates a temporary download link and revokes the URL cleanly.
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => {});
    const downloadBtn = screen.getByRole('button', { name: /download png/i });
    await act(async () => {
      fireEvent.click(downloadBtn);
    });
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test-share-4');
  });

  it('shows Canvas unavailable fallback alert when rendering rejects while keeping share links functional', async () => {
    vi.spyOn(shareCardsLib, 'renderShareCardToBlob').mockRejectedValue(
      new Error('Canvas 2D rendering is unavailable in this browser.'),
    );

    render(<ShareCardDialog open onClose={vi.fn()} payload={SPEAKER_PAYLOAD} />);

    const alertText = await screen.findByText(/canvas 2d rendering is unavailable/i);
    expect(alertText.closest('[data-slot="alert"]')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /download png/i })).toBeDisabled();
    expect(screen.getByRole('link', { name: /share on linkedin/i })).toBeInTheDocument();
  });
});
