import { useId, useState, type ReactNode } from 'react';
import { Link, NavLink, useLocation, useNavigate } from 'react-router-dom';
import {
  Activity,
  Calendar,
  ClipboardCheck,
  ListOrdered,
  LogOut,
  Mail,
  Menu,
  PanelLeft,
  QrCode,
  ScrollText,
  Settings,
  Shield,
  Ticket,
  UserCheck,
  Users,
} from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { Button } from '../ui/Button';
import { UserAvatar } from '../ui/UserAvatar';
import { AdminNavDrawer, type AdminNavItem } from './AdminNavDrawer';
import { LocaleSwitcher } from './LocaleSwitcher';
import { MobileNavDrawer } from './MobileNavDrawer';
import { ThemeToggle } from './ThemeToggle';

const ADMIN_NAV_ITEMS: readonly AdminNavItem[] = [
  { to: '/admin/events', labelKey: 'nav.adminLinks.events', Icon: Calendar },
  { to: '/admin/check-in', labelKey: 'nav.adminLinks.checkIn', Icon: QrCode },
  { to: '/admin/registrations', labelKey: 'nav.adminLinks.registrations', Icon: UserCheck },
  { to: '/admin/waitlist', labelKey: 'nav.adminLinks.waitlist', Icon: ListOrdered },
  { to: '/admin/review', labelKey: 'nav.adminLinks.review', Icon: ClipboardCheck },
  { to: '/admin/users', labelKey: 'nav.adminLinks.users', Icon: Users },
  { to: '/admin/notifications', labelKey: 'nav.adminLinks.notifications', Icon: Mail },
  { to: '/admin/settings', labelKey: 'nav.adminLinks.settings', Icon: Settings },
  { to: '/admin/health', labelKey: 'nav.adminLinks.health', Icon: Activity },
  { to: '/admin/audit-logs', labelKey: 'nav.adminLinks.auditLogs', Icon: ScrollText },
];

export function AppShell({ children }: { children: ReactNode }) {
  const { user, isAdmin, logout } = useAuth();
  const { t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();
  const [mobileNavOpen, setMobileNavOpen] = useState(false);
  const [adminNavOpen, setAdminNavOpen] = useState(false);
  const mobileDrawerId = useId();
  const adminDrawerId = useId();

  const inAdminArea = isAdmin && location.pathname.startsWith('/admin');
  const activeAdminItem = ADMIN_NAV_ITEMS.find(
    (item) => location.pathname === item.to || location.pathname.startsWith(`${item.to}/`),
  );

  const handleLogout = () => {
    logout();
    navigate('/events');
  };

  return (
    <div className="app-shell">
      <a href="#main-content" className="skip-link">
        {t('nav.skipToContent')}
      </a>

      <header className="app-header">
        <div className="app-header-inner">
          <div className="header-brand-row">
            <Link to="/events" className="brand-link">
              <span className="brand-mark" aria-hidden="true">
                E
              </span>
              <span>EventHub</span>
            </Link>

            <nav className="header-nav" aria-label={t('nav.primaryNavLabel')}>
              <NavLink
                to="/events"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Calendar size={15} aria-hidden="true" />
                <span>{t('nav.events')}</span>
              </NavLink>

              {user ? (
                <NavLink
                  to="/me/participations"
                  className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                >
                  <Ticket size={15} aria-hidden="true" />
                  <span>{t('nav.myParticipations')}</span>
                </NavLink>
              ) : null}

              {isAdmin ? (
                <NavLink
                  to="/admin/events"
                  className={({ isActive }) =>
                    `nav-link ${isActive || location.pathname.startsWith('/admin') ? 'active' : ''}`
                  }
                >
                  <Shield size={15} aria-hidden="true" />
                  <span>{t('nav.adminSection')}</span>
                </NavLink>
              ) : null}
            </nav>
          </div>

          <div className="header-right-cluster">
            <div className="header-desktop-controls">
              <LocaleSwitcher variant="compact" />
              <ThemeToggle variant="compact" />

              {user ? (
                <>
                  <NavLink
                    to="/me"
                    className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                    aria-label={user.name}
                    title={user.email}
                  >
                    <UserAvatar
                      avatar={user.avatar ?? null}
                      name={user.name}
                      userId={user.id}
                      size={32}
                      decorative
                    />
                    <span>{user.name}</span>
                  </NavLink>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={handleLogout}
                    aria-label={t('nav.logout')}
                  >
                    <LogOut size={14} aria-hidden="true" />
                    <span>{t('nav.logout')}</span>
                  </Button>
                </>
              ) : (
                <>
                  <Link to="/login" className="btn btn-secondary btn-sm">
                    {t('nav.login')}
                  </Link>
                  <Link to="/register" className="btn btn-primary btn-sm">
                    {t('nav.register')}
                  </Link>
                </>
              )}
            </div>

            <div className="header-mobile-actions">
              {user ? (
                <NavLink
                  to="/me"
                  className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                  aria-label={user.name}
                  title={user.email}
                >
                  <UserAvatar
                    avatar={user.avatar ?? null}
                    name={user.name}
                    userId={user.id}
                    size={32}
                    decorative
                  />
                </NavLink>
              ) : (
                <Link to="/login" className="btn btn-secondary btn-sm">
                  {t('nav.login')}
                </Link>
              )}

              <Button
                type="button"
                variant="secondary"
                size="sm"
                className="mobile-menu-trigger"
                aria-expanded={mobileNavOpen}
                aria-controls={mobileDrawerId}
                aria-label={t('nav.menuOpen')}
                onClick={() => setMobileNavOpen(true)}
              >
                <Menu size={18} aria-hidden="true" />
              </Button>
            </div>
          </div>
        </div>
      </header>

      <MobileNavDrawer
        id={mobileDrawerId}
        open={mobileNavOpen}
        user={user}
        isAdmin={isAdmin}
        onClose={() => setMobileNavOpen(false)}
        onLogout={handleLogout}
      />

      <main id="main-content" className="app-main">
        {inAdminArea ? (
          <>
            <AdminNavDrawer
              id={adminDrawerId}
              open={adminNavOpen}
              items={ADMIN_NAV_ITEMS}
              onClose={() => setAdminNavOpen(false)}
            />
            <div className="admin-layout">
              <aside className="admin-sidebar" aria-label={t('nav.adminNavLabel')}>
                <div className="sidebar-label">{t('nav.adminSidebarHeading')}</div>
                {ADMIN_NAV_ITEMS.map(({ to, labelKey, Icon }) => (
                  <NavLink
                    key={to}
                    to={to}
                    className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                  >
                    <Icon size={15} aria-hidden="true" />
                    <span>{t(labelKey)}</span>
                  </NavLink>
                ))}
              </aside>

              <div className="admin-content-area">
                <div className="admin-mobile-bar">
                  <div className="min-w-0">
                    <div className="text-xs text-subtle">{t('nav.adminCurrentLabel')}</div>
                    <div className="font-semibold text-sm">
                      {activeAdminItem ? t(activeAdminItem.labelKey) : t('nav.adminArea')}
                    </div>
                  </div>
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    className="admin-mobile-bar-btn"
                    aria-expanded={adminNavOpen}
                    aria-controls={adminDrawerId}
                    aria-label={t('nav.adminMenuOpen')}
                    onClick={() => setAdminNavOpen(true)}
                  >
                    <PanelLeft size={16} aria-hidden="true" />
                    <span>{t('nav.adminMenuTitle')}</span>
                  </Button>
                </div>

                {children}
              </div>
            </div>
          </>
        ) : (
          children
        )}
      </main>

      <footer className="app-footer">
        <div className="app-footer-inner">
          <span>{t('nav.footerTagline')}</span>
          <span>{t('nav.footerSubline')}</span>
        </div>
      </footer>
    </div>
  );
}
