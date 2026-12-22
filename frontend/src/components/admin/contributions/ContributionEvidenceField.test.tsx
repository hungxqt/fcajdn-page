import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import { EVIDENCE_MAX_BYTES } from '@/lib/contributionsApi';
import { ContributionEvidenceField, type EvidenceItem } from './ContributionEvidenceField';
import { EVIDENCE_TOO_LARGE_MESSAGE, evidenceFileProblem } from './evidenceRules';

function fileOfSize(name: string, type: string, size: number): File {
  const file = new File(['%PDF-1.4'], name, { type });
  Object.defineProperty(file, 'size', { value: size });
  return file;
}

function Harness({ onChange }: { onChange?: (items: EvidenceItem[]) => void }) {
  const [items, setItems] = useState<EvidenceItem[]>([]);
  return (
    <ContributionEvidenceField
      value={items}
      onChange={(next) => {
        setItems(next);
        onChange?.(next);
      }}
    />
  );
}

function chooseFile(file: File) {
  fireEvent.change(screen.getByLabelText(/Upload a file/), { target: { files: [file] } });
}

describe('ContributionEvidenceField (evidence dialog, design 4.13)', () => {
  beforeEach(() => setCsrfToken('test-csrf'));

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('checks the type and the 10 MiB limit before uploading', () => {
    expect(evidenceFileProblem(fileOfSize('a.pdf', 'application/pdf', EVIDENCE_MAX_BYTES))).toBeNull();
    expect(evidenceFileProblem(fileOfSize('a.pdf', 'application/pdf', EVIDENCE_MAX_BYTES + 1))).toBe(
      EVIDENCE_TOO_LARGE_MESSAGE,
    );
    expect(evidenceFileProblem(fileOfSize('a.txt', 'text/plain', 10))).toMatch(/PDF, PNG, JPEG or WebP/);
  });

  it('refuses a file over 10 MiB without sending it', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    render(<Harness />);
    chooseFile(fileOfSize('big.pdf', 'application/pdf', EVIDENCE_MAX_BYTES + 1));
    expect(await screen.findByRole('alert')).toHaveTextContent('The file exceeds the 10 MiB limit.');
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('refuses an unsupported type without sending it', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    render(<Harness />);
    chooseFile(fileOfSize('notes.txt', 'text/plain', 100));
    expect(await screen.findByRole('alert')).toHaveTextContent('Select a PDF, PNG, JPEG or WebP file.');
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it("maps any 413, including nginx's HTML 413, to the 10 MiB message", async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('<html><body>413 Request Entity Too Large</body></html>', {
        status: 413,
        headers: { 'Content-Type': 'text/html' },
      }),
    );
    render(<Harness />);
    chooseFile(fileOfSize('proof.pdf', 'application/pdf', 2048));
    expect(await screen.findByRole('alert')).toHaveTextContent('The file exceeds the 10 MiB limit.');
  });

  it('adds an uploaded file as evidence_id and a link as url', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      Response.json(
        {
          id: 'ev-1',
          evidence_type: 'file',
          original_filename: 'proof.pdf',
          content_type: 'application/pdf',
          size_bytes: 2048,
          sha256: 'a'.repeat(64),
          status: 'pending',
          expires_at: '2026-12-22T10:00:00Z',
          created_at: '2026-12-22T09:00:00Z',
        },
        { status: 201 },
      ),
    );
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);
    chooseFile(fileOfSize('proof.pdf', 'application/pdf', 2048));
    expect(await screen.findByText('proof.pdf')).toBeInTheDocument();
    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/admin/contributions/evidence',
      expect.objectContaining({ method: 'POST' }),
    );
    expect(onChange).toHaveBeenLastCalledWith([{ input: { evidence_id: 'ev-1' }, label: 'proof.pdf' }]);

    fireEvent.change(screen.getByLabelText(/Or add a link/), { target: { value: 'http://example.test/x' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Links must start with https://.');
    fireEvent.change(screen.getByLabelText(/Or add a link/), { target: { value: 'https://example.test/x' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() =>
      expect(onChange).toHaveBeenLastCalledWith([
        { input: { evidence_id: 'ev-1' }, label: 'proof.pdf' },
        { input: { url: 'https://example.test/x' }, label: 'https://example.test/x' },
      ]),
    );
  });
});
