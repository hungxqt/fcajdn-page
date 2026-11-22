import * as React from 'react';
import { cn } from '@/lib/utils';

type NativeModalContextValue = {
  open: boolean;
  setOpen: (open: boolean) => void;
  titleId: string;
  descriptionId: string;
  hasDescription: boolean;
  setHasDescription: React.Dispatch<React.SetStateAction<boolean>>;
  triggerRef: React.RefObject<HTMLElement | null>;
  openerRef: React.RefObject<HTMLElement | null>;
};

const NativeModalContext = React.createContext<NativeModalContextValue | null>(null);

function useNativeModalContext(componentName: string): NativeModalContextValue {
  const ctx = React.useContext(NativeModalContext);
  if (!ctx) {
    throw new Error(`${componentName} must be rendered within its Root provider.`);
  }
  return ctx;
}

const FOCUSABLE_SELECTOR =
  'a[href], area[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => !el.hasAttribute('disabled') && !el.closest('[inert], [hidden]'),
  );
}

function assignRef<T>(ref: React.Ref<T> | undefined, value: T | null) {
  if (!ref) return;
  if (typeof ref === 'function') {
    ref(value);
  } else {
    (ref as React.MutableRefObject<T | null>).current = value;
  }
}

export interface NativeModalRootProps {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  children?: React.ReactNode;
}

export function NativeModalRoot({
  open: controlledOpen,
  defaultOpen = false,
  onOpenChange,
  children,
}: NativeModalRootProps) {
  const [uncontrolledOpen, setUncontrolledOpen] = React.useState(defaultOpen);
  const isControlled = controlledOpen !== undefined;
  const open = isControlled ? controlledOpen : uncontrolledOpen;
  const [hasDescription, setHasDescription] = React.useState(false);

  const titleId = React.useId();
  const descriptionId = React.useId();
  const triggerRef = React.useRef<HTMLElement | null>(null);
  const openerRef = React.useRef<HTMLElement | null>(null);

  React.useInsertionEffect(() => {
    if (open && !openerRef.current && typeof document !== 'undefined') {
      const active = document.activeElement;
      if (active instanceof HTMLElement && active !== document.body && !active.closest('dialog')) {
        openerRef.current = active;
      } else if (triggerRef.current) {
        openerRef.current = triggerRef.current;
      }
    }
  }, [open]);

  const setOpen = React.useCallback(
    (nextOpen: boolean) => {
      if (!isControlled) {
        setUncontrolledOpen(nextOpen);
      }
      onOpenChange?.(nextOpen);
    },
    [isControlled, onOpenChange],
  );

  const value = React.useMemo<NativeModalContextValue>(
    () => ({
      open,
      setOpen,
      titleId,
      descriptionId,
      hasDescription,
      setHasDescription,
      triggerRef,
      openerRef,
    }),
    [open, setOpen, titleId, descriptionId, hasDescription],
  );

  return <NativeModalContext.Provider value={value}>{children}</NativeModalContext.Provider>;
}

export interface NativeModalTriggerProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  asChild?: boolean;
}

export function NativeModalTrigger({
  asChild = false,
  children,
  className,
  onClick,
  ...props
}: NativeModalTriggerProps) {
  const { setOpen, triggerRef, openerRef } = useNativeModalContext('Trigger');

  const handleTriggerClick = (event: React.MouseEvent<HTMLElement>) => {
    triggerRef.current = event.currentTarget;
    openerRef.current = event.currentTarget;
    onClick?.(event as React.MouseEvent<HTMLButtonElement>);
    if (!event.defaultPrevented) {
      setOpen(true);
    }
  };

  if (asChild && React.isValidElement(children)) {
    const childProps = children.props as {
      className?: string;
      onClick?: (event: React.MouseEvent<HTMLElement>) => void;
    };
    return React.cloneElement(children, {
      ...props,
      ...(className || childProps.className
        ? { className: cn(className, childProps.className) }
        : {}),
      onClick: (event: React.MouseEvent<HTMLElement>) => {
        childProps.onClick?.(event);
        handleTriggerClick(event);
      },
    } as Partial<unknown>);
  }

  return (
    <button
      ref={triggerRef as React.RefObject<HTMLButtonElement | null>}
      type="button"
      className={className}
      onClick={handleTriggerClick}
      {...props}
    >
      {children}
    </button>
  );
}

export interface NativeModalCloseProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  asChild?: boolean;
}

export function NativeModalClose({
  asChild = false,
  children,
  className,
  onClick,
  ...props
}: NativeModalCloseProps) {
  const { setOpen } = useNativeModalContext('Close');

  const handleCloseClick = (event: React.MouseEvent<HTMLElement>) => {
    onClick?.(event as React.MouseEvent<HTMLButtonElement>);
    if (!event.defaultPrevented) {
      setOpen(false);
    }
  };

  if (asChild && React.isValidElement(children)) {
    const childProps = children.props as {
      className?: string;
      onClick?: (event: React.MouseEvent<HTMLElement>) => void;
    };
    return React.cloneElement(children, {
      ...props,
      ...(className || childProps.className
        ? { className: cn(className, childProps.className) }
        : {}),
      onClick: (event: React.MouseEvent<HTMLElement>) => {
        childProps.onClick?.(event);
        handleCloseClick(event);
      },
    } as Partial<unknown>);
  }

  return (
    <button
      type="button"
      className={className}
      onClick={handleCloseClick}
      {...props}
    >
      {children}
    </button>
  );
}

export interface NativeModalContentProps
  extends Omit<React.DialogHTMLAttributes<HTMLDialogElement>, 'open'> {
  ref?: React.Ref<HTMLDialogElement>;
  onOpenAutoFocus?: (event: Event) => void;
  onCloseAutoFocus?: (event: Event) => void;
  onEscapeKeyDown?: (event: Event) => void;
  onPointerDownOutside?: (event: Event) => void;
}

export function NativeModalContent({
  ref,
  children,
  onOpenAutoFocus,
  onCloseAutoFocus,
  onEscapeKeyDown,
  onPointerDownOutside,
  onKeyDown,
  onCancel,
  onClick,
  ...props
}: NativeModalContentProps) {
  const { open, setOpen, titleId, descriptionId, hasDescription, openerRef, triggerRef } =
    useNativeModalContext('Content');
  const internalRef = React.useRef<HTMLDialogElement | null>(null);
  const onOpenAutoFocusRef = React.useRef(onOpenAutoFocus);
  const onCloseAutoFocusRef = React.useRef(onCloseAutoFocus);

  React.useInsertionEffect(() => {
    onOpenAutoFocusRef.current = onOpenAutoFocus;
    onCloseAutoFocusRef.current = onCloseAutoFocus;
  });

  const handleDialogRef = React.useCallback(
    (node: HTMLDialogElement | null) => {
      internalRef.current = node;
      assignRef(ref, node);
    },
    [ref],
  );

  React.useLayoutEffect(() => {
    if (!open) return;
    const dialog = internalRef.current;
    if (!dialog) return;
    const fallbackTrigger = triggerRef.current;

    if (!openerRef.current && typeof document !== 'undefined') {
      const active = document.activeElement;
      if (active instanceof HTMLElement && active !== document.body && !dialog.contains(active)) {
        openerRef.current = active;
      } else if (fallbackTrigger) {
        openerRef.current = fallbackTrigger;
      }
    }

    if (typeof dialog.showModal === 'function') {
      if (!dialog.hasAttribute('open')) {
        dialog.showModal();
      }
    } else {
      dialog.setAttribute('open', '');
    }

    let autoFocusPrevented = false;
    if (onOpenAutoFocusRef.current) {
      const event = new CustomEvent('openAutoFocus', { cancelable: true });
      onOpenAutoFocusRef.current(event);
      autoFocusPrevented = event.defaultPrevented;
    }

    if (!autoFocusPrevented && !dialog.contains(document.activeElement)) {
      const target =
        dialog.querySelector<HTMLElement>('[autofocus]') ??
        getFocusableElements(dialog)[0] ??
        dialog;
      target.focus();
    }

    return () => {
      if (typeof dialog.close === 'function') {
        if (dialog.hasAttribute('open')) {
          dialog.close();
        }
      } else {
        dialog.removeAttribute('open');
      }

      let closeFocusPrevented = false;
      if (onCloseAutoFocusRef.current) {
        const event = new CustomEvent('closeAutoFocus', { cancelable: true });
        onCloseAutoFocusRef.current(event);
        closeFocusPrevented = event.defaultPrevented;
      }

      if (!closeFocusPrevented) {
        const opener = openerRef.current ?? fallbackTrigger;
        if (opener?.isConnected) {
          opener.focus();
        }
        openerRef.current = null;
      }
    };
  }, [open, openerRef, triggerRef]);

  if (!open) return null;

  const ariaLabelledBy =
    'aria-labelledby' in props ? props['aria-labelledby'] : titleId;
  const ariaDescribedBy =
    'aria-describedby' in props
      ? props['aria-describedby']
      : hasDescription
        ? descriptionId
        : undefined;

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDialogElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented) return;

    if (event.key === 'Escape') {
      onEscapeKeyDown?.(event.nativeEvent);
      if (event.defaultPrevented || event.nativeEvent.defaultPrevented) return;
      event.preventDefault();
      setOpen(false);
      return;
    }

    if (event.key === 'Tab') {
      const dialog = internalRef.current;
      if (!dialog) return;
      const focusables = getFocusableElements(dialog);
      if (focusables.length === 0) {
        event.preventDefault();
        dialog.focus();
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement as HTMLElement | null;

      if (event.shiftKey) {
        if (!active || active === first || !dialog.contains(active)) {
          event.preventDefault();
          last.focus();
        }
      } else if (!active || active === last || !dialog.contains(active)) {
        event.preventDefault();
        first.focus();
      }
    }
  };

  const handleCancel = (event: React.SyntheticEvent<HTMLDialogElement>) => {
    onCancel?.(event);
    event.preventDefault();
    if (!event.defaultPrevented) {
      onEscapeKeyDown?.(event.nativeEvent);
    }
    if (!event.nativeEvent.defaultPrevented) {
      setOpen(false);
    }
  };

  const handleClick = (event: React.MouseEvent<HTMLDialogElement>) => {
    onClick?.(event);
    if (event.defaultPrevented) return;
    const dialog = internalRef.current;
    if (!dialog || event.target !== dialog) return;

    const rect = dialog.getBoundingClientRect();
    const clickedBackdrop =
      rect.width > 0 &&
      rect.height > 0 &&
      (event.clientX < rect.left ||
        event.clientX > rect.right ||
        event.clientY < rect.top ||
        event.clientY > rect.bottom);

    if (!clickedBackdrop) return;
    onPointerDownOutside?.(event.nativeEvent);
    if (!event.nativeEvent.defaultPrevented) {
      setOpen(false);
    }
  };

  return (
    <dialog
      ref={handleDialogRef}
      data-state={open ? 'open' : 'closed'}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      onCancel={handleCancel}
      onClick={handleClick}
      {...props}
      aria-labelledby={ariaLabelledBy}
      aria-describedby={ariaDescribedBy}
    >
      {children}
    </dialog>
  );
}

export function NativeModalTitle({
  id,
  ...props
}: React.HTMLAttributes<HTMLHeadingElement>) {
  const { titleId } = useNativeModalContext('Title');
  return <h2 id={id ?? titleId} {...props} />;
}

export function NativeModalDescription({
  id,
  ...props
}: React.HTMLAttributes<HTMLParagraphElement>) {
  const { descriptionId, setHasDescription } = useNativeModalContext('Description');

  React.useEffect(() => {
    setHasDescription(true);
    return () => setHasDescription(false);
  }, [setHasDescription]);

  return <p id={id ?? descriptionId} {...props} />;
}
