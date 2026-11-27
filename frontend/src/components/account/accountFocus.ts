import { useEffect, useRef, useState, type MouseEvent } from 'react';

const passwordSectionFragments = new Set([
  '#change-password',
  '#current-password',
  '#new-password',
  '#confirm-new-password',
  '#set-initial-password',
  '#set-initial-password-confirm',
]);

export function isPasswordSectionFragment(hash: string): boolean {
  return passwordSectionFragments.has(hash);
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
