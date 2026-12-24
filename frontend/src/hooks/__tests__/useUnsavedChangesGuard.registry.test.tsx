import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Link, RouterProvider, createMemoryRouter } from 'react-router-dom';
import {
  bypassAllUnsavedChanges,
  hasActiveUnsavedChanges,
  useUnsavedChangesGuard,
} from '../useUnsavedChangesGuard';

function GuardedForm({ label }: { label: string }) {
  const [dirty, setDirty] = useState(false);
  const { dialog } = useUnsavedChangesGuard(dirty);
  return (
    <div>
      <button type="button" onClick={() => setDirty(true)}>
        Edit {label}
      </button>
      <button type="button" onClick={() => setDirty(false)}>
        Save {label}
      </button>
      {dialog}
    </div>
  );
}

function dispatchBeforeUnload(): boolean {
  const event = new Event('beforeunload', { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

afterEach(() => {
  cleanup();
});

describe('unsaved-changes registry (ADR-multi-account 3.9.3)', () => {
  it('reports active guards while a form is dirty, and forgets them when clean or unmounted', () => {
    const view = render(
      <>
        <GuardedForm label="one" />
        <GuardedForm label="two" />
      </>,
    );
    expect(hasActiveUnsavedChanges()).toBe(false);

    fireEvent.click(screen.getByRole('button', { name: 'Edit one' }));
    expect(hasActiveUnsavedChanges()).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: 'Edit two' }));
    fireEvent.click(screen.getByRole('button', { name: 'Save one' }));
    expect(hasActiveUnsavedChanges()).toBe(true);

    view.unmount();
    expect(hasActiveUnsavedChanges()).toBe(false);
  });

  it('bypassAllUnsavedChanges lets a reload through without the beforeunload prompt', () => {
    render(
      <>
        <GuardedForm label="one" />
        <GuardedForm label="two" />
      </>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Edit one' }));
    fireEvent.click(screen.getByRole('button', { name: 'Edit two' }));
    expect(dispatchBeforeUnload()).toBe(true);

    bypassAllUnsavedChanges();
    expect(hasActiveUnsavedChanges()).toBe(false);
    expect(dispatchBeforeUnload()).toBe(false);
  });

  it('bypassAllUnsavedChanges also lets in-app navigation through the router blocker', async () => {
    const router = createMemoryRouter(
      [
        {
          path: '/form',
          element: (
            <>
              <GuardedForm label="one" />
              <Link to="/other">Go elsewhere</Link>
            </>
          ),
        },
        { path: '/other', element: <h1>Other page</h1> },
      ],
      { initialEntries: ['/form'] },
    );
    render(<RouterProvider router={router} />);
    fireEvent.click(screen.getByRole('button', { name: 'Edit one' }));

    bypassAllUnsavedChanges();
    fireEvent.click(screen.getByRole('link', { name: 'Go elsewhere' }));
    expect(await screen.findByRole('heading', { name: 'Other page' })).toBeInTheDocument();
    expect(screen.queryByText('Leave without saving?')).not.toBeInTheDocument();
  });

  it('a form that becomes dirty again after a save is guarded again', () => {
    render(<GuardedForm label="one" />);
    fireEvent.click(screen.getByRole('button', { name: 'Edit one' }));
    bypassAllUnsavedChanges();
    fireEvent.click(screen.getByRole('button', { name: 'Save one' }));
    fireEvent.click(screen.getByRole('button', { name: 'Edit one' }));
    expect(hasActiveUnsavedChanges()).toBe(true);
    expect(dispatchBeforeUnload()).toBe(true);
  });
});
