import { useEffect, useId, useRef } from 'react';
import type { LucideIcon } from 'lucide-react';
import { X } from 'lucide-react';
import { NavLink, useLocation } from 'react-router-dom';
import { useI18n, type MessageKey } from '../../i18n/I18nContext';
import { Button } from '../ui/Button';

export interface AdminNavItem {
  to: string;
  labelKey: MessageKey;
  Icon: LucideIcon;
}

interface AdminNavDrawerProps {
  id: string;
  open: boolean;
  items: readonly AdminNavItem[];
  onClose: () => void;
}

export function AdminNavDrawer({ id, open, items, onClose }: AdminNavDrawerProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const titleId = useId();
  const { pathname } = useLocation();
  const { t } = useI18n();
  const prevPathRef = useRef(pathname);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  useEffect(() => {
    if (prevPathRef.current !== pathname) {
      prevPathRef.current = pathname;
      if (open) onClose();
    }
  }, [pathname, open, onClose]);

  useEffect(() => {
    if (!open || typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return;
    }
    const mql = window.matchMedia('(min-width: 901px)');
    const onChange = (e: MediaQueryListEvent) => {
      if (e.matches) onClose();
    };
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', onChange);
      return () => mql.removeEventListener('change', onChange);
    }
    mql.addListener(onChange);
    return () => mql.removeListener(onChange);
  }, [open, onClose]);

  const dialogProps = {
    closedby: 'any',
  } as Record<string, string>;

  return (
    <dialog
      ref={dialogRef}
      id={id}
      className="drawer-dialog drawer-dialog--left"
      aria-labelledby={titleId}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current) {
          onClose();
        }
      }}
      {...dialogProps}
    >
      {open ? (
        <div className="drawer-panel">
          <div className="drawer-header">
            <div id={titleId} className="font-semibold">
              {t('nav.adminMenuTitle')}
            </div>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="drawer-close-btn"
              aria-label={t('nav.adminMenuClose')}
              onClick={onClose}
            >
              <X size={18} aria-hidden="true" />
            </Button>
          </div>

          <div className="drawer-body">
            <nav className="drawer-nav-list" aria-label={t('nav.adminMenuTitle')}>
              {items.map(({ to, labelKey, Icon }) => (
                <NavLink
                  key={to}
                  to={to}
                  className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                  onClick={onClose}
                >
                  <Icon size={17} aria-hidden="true" />
                  <span>{t(labelKey)}</span>
                </NavLink>
              ))}
            </nav>
          </div>
        </div>
      ) : null}
    </dialog>
  );
}
