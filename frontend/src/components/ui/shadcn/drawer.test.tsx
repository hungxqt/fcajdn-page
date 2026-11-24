import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { vi } from 'vitest';
import { Drawer, DrawerContent, DrawerTitle, DrawerTrigger } from './drawer';

function DrawerHarness() {
  const [open, setOpen] = useState(false);
  return (
    <Drawer open={open} onOpenChange={setOpen}>
      <DrawerTrigger>Open code entry</DrawerTrigger>
      <DrawerContent>
        <DrawerTitle>Enter ticket code</DrawerTitle>
        <label htmlFor="drawer-ticket">Ticket code</label>
        <input id="drawer-ticket" autoFocus />
        <button type="button">Confirm</button>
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
    render(<><DrawerHarness /><button type="button">Page background</button></>);
    const trigger = screen.getByRole('button', { name: 'Open code entry' });

    trigger.focus();
    await user.keyboard('{Enter}');
    const dialog = await screen.findByRole('dialog', { name: 'Enter ticket code' });
    expect(dialog.tagName).toBe('DIALOG');
    expect(dialog).toHaveAttribute('open');
    expect(screen.getByLabelText('Ticket code')).toHaveFocus();

    await user.keyboard('{Shift>}{Tab}{/Shift}');
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
    expect(screen.getByRole('button', { name: 'Page background' })).not.toHaveFocus();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });
});
