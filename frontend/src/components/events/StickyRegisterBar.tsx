import { useContext, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { BottomActionsSlotContext } from '../layout/BottomActionsSlotContext';

interface StickyRegisterBarProps {
  visible?: boolean;
  status?: string;
  description?: string;
  reviewNotice?: string;
  children?: ReactNode;
}

export function StickyRegisterBar({ visible = true, status, description, reviewNotice, children }: StickyRegisterBarProps) {
  const bottomActionsSlot = useContext(BottomActionsSlotContext);
  if (!bottomActionsSlot && !visible) return null;

  const position = bottomActionsSlot ? 'sticky shrink-0' : 'fixed inset-x-0';
  const bar = (
    <div
      className={`sticky-register-bar-layout glass ${position} bottom-0 z-40 items-center justify-between gap-2 border-t px-ext-16 py-4 ${reviewNotice ? 'h-auto! flex-wrap' : ''} ${visible ? '' : 'invisible'}`}
      aria-hidden={!visible || undefined}
      inert={!visible}
      data-slot="sticky-register-bar"
      role="region"
      aria-label="Participation actions"
    >
      {status || description ? (
        <div className="min-w-0">
          {status ? <p className="ui-m-0 text-sm font-medium leading-tight text-text-strong">{status}</p> : null}
          {description ? <p className="ui-m-0 text-xs leading-tight text-text-muted">{description}</p> : null}
        </div>
      ) : null}
      {children ? <div className="min-w-0">{children}</div> : null}
      {reviewNotice ? <p className="ui-m-0 basis-full text-xs leading-tight text-text-muted">{reviewNotice}</p> : null}
    </div>
  );

  return bottomActionsSlot ? createPortal(bar, bottomActionsSlot) : bar;
}
