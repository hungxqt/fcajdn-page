import { useId, useLayoutEffect, useRef, type ReactNode, type SyntheticEvent } from 'react';
import { LoaderCircle } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import { bypassAllUnsavedChanges } from '@/hooks/useUnsavedChangesGuard';
import { currentDocumentPath, hardNavigate } from '@/lib/accountContext';

export interface AccountTransitionOverlayProps {
  /** Display name of the account this browser now uses, when known. */
  accountName?: string | null;
  /** True while the tab reloads on its own (no unsaved changes in this tab). */
  reloading?: boolean;
  /** A second action next to "Reload as …" (for example "Switch back to <A>"). */
  secondaryAction?: ReactNode;
  /**
   * `paused` (default): another tab changed this browser's account. `switching`: this tab is
   * switching on purpose and shows only its progress.
   */
  variant?: 'paused' | 'switching';
  /** Progress text of a `switching` overlay (default "Loading <name>…"). */
  status?: string;
}

/**
 * Full-viewport neutral overlay shown when this browser changed to another account than the
 * one this tab renders (ADR-multi-account 3.9.3), and while this tab switches on purpose (3.9.4).
 * It is a native modal `<dialog>`: the page behind is inert and focus stays in the overlay, above
 * any dialog the page had open. It cannot be dismissed; the tab leaves it only by reloading as the
 * new account, or in place when the browser returns to the account this tab was built for.
 */
export function AccountTransitionOverlay({
  accountName,
  reloading = false,
  secondaryAction,
  variant = 'paused',
  status,
}: AccountTransitionOverlayProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const primaryRef = useRef<HTMLButtonElement | null>(null);
  const titleId = useId();
  const descriptionId = useId();
  const name = accountName?.trim() || null;
  const switching = variant === 'switching';

  useLayoutEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return undefined;
    const open = () => {
      if (dialog.isConnected && !dialog.hasAttribute('open')) {
        if (typeof dialog.showModal === 'function') dialog.showModal();
        else dialog.setAttribute('open', '');
      }
      // React does not render `autofocus`, so the dialog focusing steps cannot find it.
      if (!dialog.contains(document.activeElement)) primaryRef.current?.focus();
    };
    open();
    // Esc and the back gesture must not uncover the previous account's page.
    dialog.addEventListener('close', open);
    return () => {
      dialog.removeEventListener('close', open);
      if (dialog.hasAttribute('open')) {
        if (typeof dialog.close === 'function') dialog.close();
        else dialog.removeAttribute('open');
      }
    };
  }, []);

  const preventDismiss = (event: SyntheticEvent<HTMLDialogElement>) => {
    event.preventDefault();
  };

  const reloadAsNewAccount = () => {
    bypassAllUnsavedChanges();
    hardNavigate(currentDocumentPath());
  };

  const busy = switching || reloading;
  const progress = switching
    ? (status ?? (name ? `Loading ${name}…` : 'Loading…'))
    : reloading
      ? name
        ? `Loading ${name}…`
        : 'Loading…'
      : null;

  return (
    <dialog
      ref={dialogRef}
      data-slot="account-transition-overlay"
      data-variant={variant}
      aria-labelledby={titleId}
      aria-describedby={switching ? undefined : descriptionId}
      aria-busy={busy}
      onCancel={preventDismiss}
      // `closedby` is not in React's DOM types yet; "none" leaves closing to this component.
      {...({ closedby: 'none' } as Record<string, string>)}
      className="fixed inset-0 m-0 box-border h-full max-h-none w-full max-w-none overflow-y-auto border-0 bg-surface-base p-ext-16 font-sans text-text-default"
    >
      <div className="mx-auto ui-flex min-h-full max-w-modal ui-flex-col ui-items-center ui-justify-center ui-gap-6 text-center">
        <div className="ui-flex ui-flex-col ui-items-center ui-gap-2">
          <h1 id={titleId} className="ui-m-0 text-lg ui-font-semibold text-text-strong text-balance">
            {switching
              ? name
                ? `Switching to ${name}`
                : 'Switching accounts'
              : 'This browser switched to another account'}
          </h1>
          {switching ? null : (
            <p id={descriptionId} className="ui-m-0 ui-text-sm text-text-muted text-pretty">
              {name
                ? `This browser is now signed in as ${name}. This tab still shows the previous account, so it is paused.`
                : 'This browser is now signed in to another account. This tab still shows the previous account, so it is paused.'}
              {reloading ? null : ' Reloading discards the unsaved changes in this tab.'}
            </p>
          )}
        </div>
        {progress ? (
          <p role="status" className="ui-m-0 ui-flex ui-items-center ui-gap-2 ui-text-sm text-text-muted">
            <LoaderCircle aria-hidden="true" className="size-4 shrink-0 animate-spin motion-reduce:animate-none" />
            {progress}
          </p>
        ) : null}
        {switching ? null : (
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-center ui-gap-3">
            <Button ref={primaryRef} type="button" onClick={reloadAsNewAccount}>
              {name ? `Reload as ${name}` : 'Reload'}
            </Button>
            {secondaryAction}
          </div>
        )}
      </div>
    </dialog>
  );
}
