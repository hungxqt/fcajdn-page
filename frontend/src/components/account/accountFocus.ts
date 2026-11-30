import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from 'react';

const changePasswordFragments = new Set([
  '#change-password',
  '#current-password',
  '#new-password',
  '#confirm-new-password',
]);

export function isChangePasswordFragment(hash: string): boolean {
  return changePasswordFragments.has(hash);
}

export function isPasswordSectionFragment(hash: string): boolean {
  return isChangePasswordFragment(hash) || hash === '#set-initial-password' || hash === '#set-initial-password-confirm';
}

export function focusAccountSection(hash: string, root: ParentNode | null = document): boolean {
  const section = document.getElementById(hash.slice(1));
  if (!section || !root?.contains(section)) return false;

  const target = section.querySelector('h2, h3') ?? section;
  if (target instanceof HTMLElement) {
    if (target.tabIndex < 0) target.tabIndex = -1;
    target.focus({ preventScroll: true });
  }
  section.scrollIntoView?.({ block: 'start' });
  return true;
}

export function handleAccountSectionLink(event: MouseEvent<HTMLAnchorElement>) {
  if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0) return;
  if (focusAccountSection(event.currentTarget.hash)) event.preventDefault();
}

export function useAccountFormDisclosure(fragmentKey?: string) {
  const [override, setOverride] = useState<{ open: boolean; fragmentKey?: string }>();
  const open = override && override.fragmentKey === fragmentKey ? override.open : Boolean(fragmentKey);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const focusFirstField = useRef(false);

  const setOpen = (nextOpen: boolean) => {
    focusFirstField.current = nextOpen;
    setOverride({ open: nextOpen, fragmentKey });
    if (!nextOpen) triggerRef.current?.focus();
  };

  useLayoutEffect(() => {
    if (!open || !focusFirstField.current) return;
    focusFirstField.current = false;
    panelRef.current
      ?.querySelector<HTMLElement>('input:not([type="hidden"]):enabled, textarea:enabled, select:enabled')
      ?.focus();
  }, [open]);

  return { open, setOpen, triggerRef, panelRef };
}

export function useProfileErrorFocus() {
  const formRef = useRef<HTMLFormElement>(null);
  const [focusRequest, setFocusRequest] = useState(0);
  useEffect(() => {
    if (focusRequest) {
      formRef.current?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
    }
  }, [focusRequest]);

  return { formRef, focusFirstError: () => setFocusRequest((request) => request + 1) };
}
