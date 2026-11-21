import { useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Modal } from './Modal';

function ModalHarness({ onClose = () => undefined }: { onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>Mở hộp thoại</button>
      <Modal
        open={open}
        title="Xác nhận thao tác"
        onClose={() => {
          onClose();
          setOpen(false);
        }}
        footer={<button type="button">Xác nhận</button>}
      >
        <button type="button">Hành động đầu tiên</button>
      </Modal>
    </>
  );
}

function ConditionalModalHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>Mở đăng ký</button>
      {open ? (
        <Modal open title="Đăng ký tham dự" onClose={() => setOpen(false)}>
          <button type="button">Gửi đăng ký</button>
        </Modal>
      ) : null}
    </>
  );
}

describe('Modal', () => {
  it('keeps Tab focus inside the dialog', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    await user.click(screen.getByRole('button', { name: 'Mở hộp thoại' }));

    const dialog = screen.getByRole('dialog', { name: 'Xác nhận thao tác' });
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
    await user.click(screen.getByRole('button', { name: 'Mở hộp thoại' }));

    fireEvent.keyDown(document.activeElement ?? document, { key: 'Escape' });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('returns focus to the opener after closing', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    const opener = screen.getByRole('button', { name: 'Mở hộp thoại' });
    await user.click(opener);
    await user.keyboard('{Escape}');

    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('returns focus when the controlled modal unmounts after Escape', async () => {
    const user = userEvent.setup();
    render(<ConditionalModalHarness />);
    const opener = screen.getByRole('button', { name: 'Mở đăng ký' });
    await user.click(opener);
    await user.keyboard('{Escape}');

    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('locks body scrolling while open', async () => {
    const user = userEvent.setup();
    render(<ModalHarness />);
    await user.click(screen.getByRole('button', { name: 'Mở hộp thoại' }));

    await waitFor(() => expect(document.body).toHaveAttribute('data-scroll-locked'));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(document.body).not.toHaveAttribute('data-scroll-locked'));
  });
});
