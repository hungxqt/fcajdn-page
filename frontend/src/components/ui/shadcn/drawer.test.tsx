import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { vi } from 'vitest';
import { Drawer, DrawerContent, DrawerTitle, DrawerTrigger } from './drawer';

function DrawerHarness() {
  const [open, setOpen] = useState(false);
  return (
    <Drawer open={open} onOpenChange={setOpen}>
      <DrawerTrigger>Mở nhập mã</DrawerTrigger>
      <DrawerContent>
        <DrawerTitle>Nhập mã vé</DrawerTitle>
        <label htmlFor="drawer-ticket">Mã vé</label>
        <input id="drawer-ticket" autoFocus />
        <button type="button">Xác nhận</button>
      </DrawerContent>
    </Drawer>
  );
}

describe('Drawer keyboard behavior', () => {
  it('moves focus inside, traps Tab and restores the trigger after Escape', async () => {
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      value: vi.fn().mockReturnValue({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }),
    });
    const user = userEvent.setup();
    render(<><DrawerHarness /><button type="button">Nền trang</button></>);
    const trigger = screen.getByRole('button', { name: 'Mở nhập mã' });

    trigger.focus();
    await user.keyboard('{Enter}');
    const dialog = await screen.findByRole('dialog', { name: 'Nhập mã vé' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByLabelText('Mã vé')).toHaveFocus();

    await user.keyboard('{Shift>}{Tab}{/Shift}');
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
    expect(screen.queryByRole('button', { name: 'Nền trang' })).toBeNull();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });
});
