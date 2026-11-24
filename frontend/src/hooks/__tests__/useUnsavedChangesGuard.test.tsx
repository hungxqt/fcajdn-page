import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import {
  Link,
  MemoryRouter,
  Route,
  RouterProvider,
  Routes,
  createMemoryRouter,
} from 'react-router-dom';
import { useUnsavedChangesGuard } from '../useUnsavedChangesGuard';

function DirtyFormHarness() {
  const [dirty, setDirty] = useState(false);
  const { dialog } = useUnsavedChangesGuard(dirty);

  return (
    <div>
      <button type="button" onClick={() => setDirty(true)}>
        Make dirty
      </button>
      <Link to="/other">Go elsewhere</Link>
      {dialog}
    </div>
  );
}

afterEach(() => {
  cleanup();
});

describe('useUnsavedChangesGuard', () => {
  it('blocks navigation in Data Router via native dialog until confirmed', async () => {
    const router = createMemoryRouter(
      [
        { path: '/form', element: <DirtyFormHarness /> },
        { path: '/other', element: <h1>Other page</h1> },
      ],
      { initialEntries: ['/form'] },
    );

    render(<RouterProvider router={router} />);

    fireEvent.click(screen.getByRole('button', { name: 'Make dirty' }));
    fireEvent.click(screen.getByRole('link', { name: 'Go elsewhere' }));

    expect(await screen.findByText('Leave without saving?')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Other page' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Stay on page' }));
    expect(screen.queryByRole('heading', { name: 'Other page' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('link', { name: 'Go elsewhere' }));
    expect(await screen.findByText('Leave without saving?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Leave page' }));
    expect(await screen.findByRole('heading', { name: 'Other page' })).toBeInTheDocument();
  });

  it('falls back gracefully under legacy MemoryRouter without crashing', () => {
    render(
      <MemoryRouter initialEntries={['/form']}>
        <Routes>
          <Route path="/form" element={<DirtyFormHarness />} />
          <Route path="/other" element={<h1>Other page</h1>} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Make dirty' }));
    fireEvent.click(screen.getByRole('link', { name: 'Go elsewhere' }));
    expect(screen.getByRole('heading', { name: 'Other page' })).toBeInTheDocument();
  });
});
