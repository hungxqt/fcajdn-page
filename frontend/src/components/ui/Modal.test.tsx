import { useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Modal } from './Modal';

function ModalHarness({ onClose = () => undefined }: { onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>Open dialog</button>
      <Modal
        open={open}
        title="Confirm action"
        onClose={() => {
          onClose();
          setOpen(false);
        }}
        footer={<button type="button">Confirm</button>}
      >
        <button type="button">First action</button>
      </Modal>
    </>
  );
}

function ConditionalModalHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>Open registration</button>
      {open ? (
        <Modal open title="Registration" onClose={() => setOpen(false)}>
          <button type="button">Submit registration</button>
        </Modal>
      ) : null}
    </>
  );
}

describe('Modal', () => {
  it('keeps Tab focus inside the dialog', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    await user.click(screen.getByRole('button', { name: 'Open dialog' }));

    const dialog = screen.getByRole('dialog', { name: 'Confirm action' });
    const controls = Array.from(dialog.querySelectorAll<HTMLElement>('button'));
    expect(controls.length).toBeGreaterThan(1);

    controls.at(-1)?.focus();
    await user.tab();
    expect(dialog).toContainElement(document.activeElement as HTMLElement);

    controls[0]?.focus();
    await user.tab({ shift: true });
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
  });

  it('calls onClose when Escape is pressed', async () => {
    const onClose = vi.fn();
    const user = userEvent.setup();
    render(<ModalHarness onClose={onClose} />);
    await user.click(screen.getByRole('button', { name: 'Open dialog' }));

    fireEvent.keyDown(document.activeElement ?? document, { key: 'Escape' });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('returns focus to the opener after closing', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    const opener = screen.getByRole('button', { name: 'Open dialog' });
    await user.click(opener);
    await user.keyboard('{Escape}');

    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('returns focus when the controlled modal unmounts after Escape', async () => {
    const user = userEvent.setup();
    render(<ConditionalModalHarness />);
    const opener = screen.getByRole('button', { name: 'Open registration' });
    await user.click(opener);
    await user.keyboard('{Escape}');

    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('opens as a native modal dialog without mutating body scroll attributes', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    await user.click(screen.getByRole('button', { name: 'Open dialog' }));

    const dialog = screen.getByRole('dialog', { name: 'Confirm action' });
    expect(dialog.tagName).toBe('DIALOG');
    expect(dialog).toHaveAttribute('open');
    expect(document.body).not.toHaveAttribute('data-scroll-locked');

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it.each([
    ['sm', 'max-w-modal-sm'],
    ['md', 'max-w-modal'],
    ['lg', 'max-w-modal-lg'],
    ['xl', 'max-w-modal-xl'],
    ['full', 'max-w-none'],
  ] as const)('applies %s size variant (%s)', (size, expectedClass) => {
    render(
      <Modal open size={size} title={`Size ${size}`} onClose={() => undefined}>
        <p>Content</p>
      </Modal>,
    );

    const dialog = screen.getByRole('dialog', { name: `Size ${size}` });
    expect(dialog).toHaveAttribute('data-size', size);
    expect(dialog.className).toContain(expectedClass);
  });
});
