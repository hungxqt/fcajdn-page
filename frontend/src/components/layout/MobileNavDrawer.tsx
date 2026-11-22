import { useEffect, useId, useRef } from 'react';
import { Calendar, LogOut, Shield, Ticket, User, X } from 'lucide-react';
import { Link, NavLink, useLocation } from 'react-router-dom';
import { useI18n } from '../../i18n/I18nContext';
import type { UserView } from '../../types/api';
import { Button } from '../ui/Button';
import { UserAvatar } from '../ui/UserAvatar';
import { LocaleSwitcher } from './LocaleSwitcher';
import { ThemeToggle } from './ThemeToggle';

interface MobileNavDrawerProps {
  id: string;
  open: boolean;
  user: UserView | null;
  isAdmin: boolean;
  onClose: () => void;
  onLogout: () => void;
}

export function MobileNavDrawer({
  id,
  open,
  user,
  isAdmin,
  onClose,
  onLogout,
}: MobileNavDrawerProps) {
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
    const mql = window.matchMedia('(min-width: 769px)');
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
      className="drawer-dialog drawer-dialog--right"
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
              {t('nav.menuTitle')}
            </div>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              className="drawer-close-btn"
              aria-label={t('nav.menuClose')}
              onClick={onClose}
            >
              <X size={18} aria-hidden="true" />
            </Button>
          </div>

          <div className="drawer-body">
            <nav className="drawer-nav-list" aria-label={t('nav.menuTitle')}>
              <NavLink
                to="/events"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                onClick={onClose}
              >
                <Calendar size={17} aria-hidden="true" />
                <span>{t('nav.events')}</span>
              </NavLink>

              {user ? (
                <>
                  <NavLink
                    to="/me/participations"
                    className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                    onClick={onClose}
                  >
                    <Ticket size={17} aria-hidden="true" />
                    <span>{t('nav.myParticipations')}</span>
                  </NavLink>
                  <NavLink
                    to="/me"
                    className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                    onClick={onClose}
                  >
                    <User size={17} aria-hidden="true" />
                    <span>{t('nav.account')}</span>
                  </NavLink>
                </>
              ) : null}

              {isAdmin ? (
                <NavLink
                  to="/admin/events"
                  className={({ isActive }) =>
                    `nav-link ${isActive || pathname.startsWith('/admin') ? 'active' : ''}`
                  }
                  onClick={onClose}
                >
                  <Shield size={17} aria-hidden="true" />
                  <span>{t('nav.adminArea')}</span>
                </NavLink>
              ) : null}
            </nav>

            <div className="drawer-section">
              <span className="drawer-section-label">{t('locale.label')}</span>
              <LocaleSwitcher variant="drawer" />
            </div>

            <div className="drawer-section">
              <span className="drawer-section-label">{t('theme.label')}</span>
              <ThemeToggle variant="drawer" />
            </div>
          </div>

          <div className="drawer-footer">
            {user ? (
              <>
                <div className="flex items-center gap-3">
                  <UserAvatar
                    avatar={user.avatar ?? null}
                    name={user.name}
                    userId={user.id}
                    size={40}
                    decorative
                  />
                  <div className="min-w-0">
                    <div className="font-semibold text-sm">{user.name}</div>
                    <div className="text-xs text-subtle pre-wrap-break">{user.email}</div>
                  </div>
                </div>
                <Button
                  type="button"
                  variant="secondary"
                  onClick={() => {
                    onClose();
                    onLogout();
                  }}
                >
                  <LogOut size={16} aria-hidden="true" />
                  <span>{t('nav.logout')}</span>
                </Button>
              </>
            ) : (
              <div className="flex flex-col gap-2">
                <Link to="/login" className="btn btn-secondary" onClick={onClose}>
                  {t('nav.login')}
                </Link>
                <Link to="/register" className="btn btn-primary" onClick={onClose}>
                  {t('nav.register')}
                </Link>
              </div>
            )}
          </div>
        </div>
      ) : null}
    </dialog>
  );
}
