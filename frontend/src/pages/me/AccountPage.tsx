import { useLayoutEffect, useRef } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { AccountFrame } from '../../components/me/AccountFrame';
import { AccountSecuritySettings } from '../../components/account/AccountSecuritySettings';
import { AppearanceSettings } from '../../components/account/AppearanceSettings';
import { EmailNotificationSettings } from '../../components/account/EmailNotificationSettings';
import { ProfileSettings } from '../../components/account/ProfileSettings';
import { focusAccountSection, isPasswordSectionFragment } from '../../components/account/accountFocus';
import { useAuth } from '../../context/AuthContext';
import { useTheme } from '../../hooks/useTheme';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

const accountTabs = [
  { path: ACCOUNT_PATHS.profile, label: 'Profile', Content: ProfileSettings },
  { path: ACCOUNT_PATHS.notifications, label: 'Email & notifications', Content: EmailNotificationSettings },
  { path: ACCOUNT_PATHS.security, label: 'Security', Content: AccountSecuritySettings },
  { path: ACCOUNT_PATHS.appearance, label: 'Appearance', Content: AppearanceSettings },
];

export function AccountPage() {
  const { user } = useAuth();
  const { pathname, hash, key: locationKey } = useLocation();
  const { inkEnabled } = useTheme();
  const tabs = accountTabs.filter((entry) => inkEnabled || entry.path !== ACCOUNT_PATHS.appearance);
  const tab = tabs.find((entry) => entry.path === pathname) ?? tabs[0];
  const headingRef = useRef<HTMLHeadingElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const userId = user?.id;

  useDocumentTitle('Account settings');

  useLayoutEffect(() => {
    if (!userId) return;
    const waitsForPasswordSection = tab.path === ACCOUNT_PATHS.security && isPasswordSectionFragment(hash);
    if (!waitsForPasswordSection && hash && focusAccountSection(hash, contentRef.current)) return;
    // On the first document load (no in-app navigation yet) keep focus at the start of the page:
    // focusing the heading there makes browsers draw the keyboard focus ring.
    if (locationKey === 'default' && !hash) return;
    headingRef.current?.focus();
  }, [tab.path, hash, userId, locationKey]);

  if (!userId) return null;

  const { Content } = tab;
  return (
    <AccountFrame
      navigation={
        <nav className="account-nav" aria-label="Account settings">
          <ul className="account-nav-list">
            {tabs.map(({ path, label }) => (
              <li key={path}>
                <Link className="account-nav-link" to={path} aria-current={tab.path === path ? 'page' : undefined}>
                  {label}
                </Link>
              </li>
            ))}
          </ul>
        </nav>
      }
    >
      <div className="account-group min-w-0" ref={contentRef}>
        <h1
          ref={headingRef}
          tabIndex={-1}
          data-slot="account-heading"
          className="ui-m-0 rounded-sm text-2xl font-semibold tracking-heading text-text-strong outline-hidden focus-visible:shadow-focus sm:text-5xl"
        >
          {tab.label}
        </h1>
        <Content key={userId} />
      </div>
    </AccountFrame>
  );
}
