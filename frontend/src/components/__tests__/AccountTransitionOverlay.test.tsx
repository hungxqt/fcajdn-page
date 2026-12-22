import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AccountTransitionOverlay } from '../auth/AccountTransitionOverlay';
import { Button } from '../ui/Button';
import { hasActiveUnsavedChanges, useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import * as accountContext from '../../lib/accountContext';

function DirtyForm() {
  const { dialog } = useUnsavedChangesGuard(true);
  return (
    <>
      <label>
        Talk title
        <input defaultValue="Unsaved title" />
      </label>
      {dialog}
    </>
  );
}

function dispatchBeforeUnload(): boolean {
  const event = new Event('beforeunload', { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('AccountTransitionOverlay', () => {
  it('is an open modal dialog that names the new account and focuses the primary action', () => {
    render(<AccountTransitionOverlay accountName="Trần Thị Bình" />);
    const dialog = screen.getByRole('dialog', { name: 'This browser switched to another account' });
    expect(dialog).toHaveAttribute('open');
    expect(dialog).toHaveAttribute('aria-busy', 'false');
    expect(dialog).toHaveAttribute('closedby', 'none');
    expect(dialog).toHaveAccessibleDescription(/now signed in as Trần Thị Bình/);
    expect(dialog).toHaveAccessibleDescription(/discards the unsaved changes/);
    const reload = screen.getByRole('button', { name: 'Reload as Trần Thị Bình' });
    expect(reload).toHaveFocus();
  });

  it('cannot be dismissed with Escape', () => {
    render(<AccountTransitionOverlay accountName="Bình" />);
    const dialog = screen.getByRole('dialog', { name: 'This browser switched to another account' });
    const cancel = new Event('cancel', { cancelable: true });
    dialog.dispatchEvent(cancel);
    expect(cancel.defaultPrevented).toBe(true);
    expect(dialog).toHaveAttribute('open');
  });

  it('shows a busy state while the tab reloads on its own', () => {
    render(<AccountTransitionOverlay accountName="Bình" reloading />);
    const dialog = screen.getByRole('dialog', { name: 'This browser switched to another account' });
    expect(dialog).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('status')).toHaveTextContent('Loading Bình…');
  });

  it('falls back to neutral wording when the account is unknown', () => {
    render(<AccountTransitionOverlay />);
    expect(screen.getByRole('button', { name: 'Reload' })).toBeInTheDocument();
    expect(
      screen.getByRole('dialog', { name: 'This browser switched to another account' }),
    ).toHaveAccessibleDescription(/now signed in to another account/);
  });

  it('renders the secondary action slot', () => {
    render(
      <AccountTransitionOverlay
        accountName="Bình"
        secondaryAction={<Button variant="secondary">Switch back to An</Button>}
      />,
    );
    expect(screen.getByRole('button', { name: 'Switch back to An' })).toBeInTheDocument();
  });

  it('MA-T3-17 (V part): "Reload as" bypasses every unsaved-changes guard, then reloads the same path', () => {
    const navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
    render(
      <MemoryRouter>
        <DirtyForm />
        <AccountTransitionOverlay accountName="Bình" />
      </MemoryRouter>,
    );
    // The overlay does not reload by itself, and the form keeps its value behind it.
    expect(navigate).not.toHaveBeenCalled();
    expect(screen.getByLabelText('Talk title')).toHaveValue('Unsaved title');
    expect(hasActiveUnsavedChanges()).toBe(true);
    expect(dispatchBeforeUnload()).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Reload as Bình' }));
    expect(navigate).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith(accountContext.currentDocumentPath());
    expect(hasActiveUnsavedChanges()).toBe(false);
    expect(dispatchBeforeUnload()).toBe(false);
  });
});
