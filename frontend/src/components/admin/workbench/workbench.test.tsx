import '@testing-library/jest-dom/vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApprovalSplitWorkbench } from './ApprovalSplitWorkbench';
import { OutboxConfirmDialog } from './OutboxConfirmDialog';

describe('admin approval workbench', () => {
  beforeEach(() => window.localStorage.clear());

  it('runs enabled shortcuts but ignores text inputs', () => {
    const approve = vi.fn();
    const next = vi.fn();
    render(
      <ApprovalSplitWorkbench
        hasSelection
        inspector={<div>Applicant</div>}
        inspectorOpen={false}
        onInspectorOpenChange={() => undefined}
        shortcuts={{ approve, next }}
        list={<div><input aria-label="Note" /><button type="button">Selected row</button></div>}
      />,
    );
    const row = screen.getByRole('button', { name: 'Selected row' });
    row.focus();
    fireEvent.keyDown(row, { key: 'a' });
    fireEvent.keyDown(row, { key: 'j' });
    expect(approve).toHaveBeenCalledOnce();
    expect(next).toHaveBeenCalledOnce();

    const input = screen.getByRole('textbox', { name: 'Note' });
    input.focus();
    fireEvent.keyDown(input, { key: 'a' });
    expect(approve).toHaveBeenCalledOnce();

    document.body.focus();
    fireEvent.keyDown(document, { key: 'a' });
    expect(approve).toHaveBeenCalledTimes(2);
  });

  it('lets administrators disable single-key shortcuts', () => {
    const approve = vi.fn();
    render(<ApprovalSplitWorkbench hasSelection inspector={<div />} inspectorOpen={false} onInspectorOpenChange={() => undefined} shortcuts={{ approve }} list={<button type="button">Selected row</button>} />);
    fireEvent.click(screen.getByRole('button', { name: 'Shortcuts' }));
    fireEvent.click(screen.getByRole('button', { name: 'Turn off shortcuts' }));
    fireEvent.click(screen.getByRole('button', { name: 'Close guide' }));
    const row = screen.getByRole('button', { name: 'Selected row' });
    row.focus();
    fireEvent.keyDown(row, { key: 'a' });
    expect(approve).not.toHaveBeenCalled();
    expect(window.localStorage.getItem('fcaj:admin-shortcuts-enabled')).toBe('false');
  });

  it('moves focus into the drawer and returns it to the opener', async () => {
    function Harness() {
      const [open, setOpen] = useState(false);
      return <ApprovalSplitWorkbench hasSelection inspector={<div>Applicant</div>} inspectorOpen={open} onInspectorOpenChange={setOpen} shortcuts={{}} list={<button type="button" onClick={() => setOpen(true)}>Row</button>} />;
    }
    render(<Harness />);
    const opener = screen.getByRole('button', { name: 'Row' });
    opener.focus();
    fireEvent.click(opener);
    const close = screen.getByRole('button', { name: 'Close' });
    await waitFor(() => expect(close).toHaveFocus());
    fireEvent.click(close);
    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('shows recipient count, active filter, preview, and explicit final action', () => {
    render(<OutboxConfirmDialog open action="allocate extra slots" recipientCount={2} activeFilter="Event: Rust Conf" recipients={['An', 'Bình']} preview="Notification template" finalLabel="Confirm extra slot allocation" onClose={() => undefined} onConfirm={() => undefined} />);
    expect(screen.getByText('2')).toBeInTheDocument();
    expect(screen.getByText('Event: Rust Conf')).toBeInTheDocument();
    expect(screen.getByText('Notification template')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm extra slot allocation' })).toBeInTheDocument();
  });
});
