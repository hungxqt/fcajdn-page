import {
  Award,
  LoaderCircle,
  LogOut,
  QrCode,
  Settings,
  Shield,
  Ticket,
  UserPlus,
  UserRound,
  Users,
} from 'lucide-react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '@/context/AuthContext';
import { pendingCheckInsNotice, useOwnPendingCheckIns } from '@/hooks/useOwnPendingCheckIns';
import { isSwitchBlockedByLimit, memberStateLabel } from '@/lib/accountsApi';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { ACCOUNT_PATHS, authReturnPathFor, isAccountPath, withNextParam } from '@/lib/redirect';
import { Button } from '@/components/ui/Button';
import { Badge } from '@/components/ui/Card';
import { toast } from '@/components/ui/shadcn/toast';
import { UserAvatar } from '@/components/ui/UserAvatar';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/shadcn/dropdown-menu';
import { SheetClose } from '@/components/ui/shadcn/sheet';
import { ThemeMenuRadioGroup } from '@/components/theme/ThemeMenuRadioGroup';
import { ThemeSelector } from '@/components/theme/ThemeSelector';
import type { AccountMemberView } from '@/types/api';

export const mobileLinkClass =
  'ui-inline-flex min-h-ext-48 w-full ui-items-center ui-gap-3 rounded-md px-4 py-3 ui-text-sm font-medium text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none aria-[current=page]:bg-surface-muted aria-[current=page]:font-semibold aria-[current=page]:text-text-strong';

const memberButtonClass =
  'ui-m-0 ui-inline-flex min-h-ext-48 w-full ui-items-center ui-gap-3 rounded-md border-0 bg-transparent px-4 py-2 text-left font-sans ui-text-sm text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none';

interface AccountMenuProps {
  /** The admin area hides its own "Admin" link (today's behavior). */
  inAdminArea: boolean;
}

/** Shared actions of the dropdown and the mobile Sheet. */
function useAccountMenu() {
  const auth = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const fromPath = `${location.pathname}${location.search}${location.hash}`;
  const returnPath = authReturnPathFor(location.pathname, location.search);
  const others = (auth.accounts?.accounts ?? []).filter(
    (member): member is AccountMemberView & { id: string } => member.id !== null && !member.active,
  );
  const activeEntry = auth.accounts?.accounts.find((member) => member.active) ?? null;
  const limitBlocksSwitch = isSwitchBlockedByLimit(auth.accounts);
  const switching = auth.switchingAccountId !== null;

  const signOut = () => {
    auth.signOutCurrent().then(
      ({ result, chooser }) => {
        // `superseded`: this browser holds another account; the transition overlay takes over.
        // `cancelled`: the offline check-in guard's Cancel; the account stays signed in.
        if (result !== 'signed_out') return;
        navigate(chooser ? withNextParam('/accounts/choose', returnPath) : '/events');
      },
      (err: unknown) => {
        toast.error(getFriendlyErrorMessage(err));
      },
    );
  };

  const signOutAll = () => {
    auth.logoutAllAccounts().then(
      (result) => {
        if (result === 'signed_out') navigate('/events');
      },
      (err: unknown) => {
        toast.error(getFriendlyErrorMessage(err));
      },
    );
  };

  /** Switch to a ready member, or ask it to sign in again. */
  const choose = (member: AccountMemberView) => {
    if (member.state === 'ready') {
      void auth.switchAccount(member, { fromPath });
    } else if (member.state === 'reauth_required') {
      auth.requestAccountVerification(member, { fromPath });
    }
  };

  const memberDisabled = (member: AccountMemberView) =>
    switching || limitBlocksSwitch || member.state === 'unavailable';

  return {
    auth,
    location,
    returnPath,
    others,
    activeEntry,
    limitBlocksSwitch,
    signOut,
    signOutAll,
    choose,
    memberDisabled,
  };
}

function CurrentAccountSummary({ privileged }: { privileged: boolean }) {
  const { user } = useAuth();
  if (!user) return null;
  return (
    <div className="ui-flex min-w-0 ui-items-center ui-gap-3">
      <UserAvatar avatar={user.avatar ?? null} name={user.name} userId={user.id} size={40} decorative />
      <div className="min-w-0">
        <span className="block truncate text-text-strong">{user.name}</span>
        <span className="block truncate font-normal text-text-muted">{user.email}</span>
        <span className="mt-1 ui-flex ui-flex-wrap ui-gap-1">
          <Badge tone="ink">Active</Badge>
          {user.role === 'admin' ? (
            <Badge tone="outline">Admin</Badge>
          ) : privileged ? (
            <Badge tone="outline">Event staff</Badge>
          ) : null}
        </span>
      </div>
    </div>
  );
}

/**
 * The active account's own check-ins waiting to sync (ADR-multi-account 3.10.5): only the owner
 * sees them, and never another account's count.
 */
function PendingCheckInsNotice({ inSheet = false }: { inSheet?: boolean }) {
  const summary = useOwnPendingCheckIns();
  if (!summary || summary.count === 0) return null;
  const text = pendingCheckInsNotice(summary.count, summary.syncClosesAt);
  if (inSheet) {
    return <p className="ui-m-0 px-4 py-2 ui-text-xs text-text-muted">{text}</p>;
  }
  return (
    <DropdownMenuLabel className="normal-case tracking-normal font-normal text-text-muted">{text}</DropdownMenuLabel>
  );
}

function MemberSummary({ member, busy }: { member: AccountMemberView; busy: boolean }) {
  const state = memberStateLabel(member);
  return (
    <>
      {busy ? (
        <LoaderCircle aria-hidden="true" className="size-8 shrink-0 animate-spin p-1.5 motion-reduce:animate-none" />
      ) : (
        // Only initials for other accounts: no avatar request is made for them (MA-T4-08).
        <UserAvatar avatar={null} name={member.user.name} size={32} decorative />
      )}
      <span className="min-w-0 flex-1">
        <span className="block truncate">{member.user.name}</span>
        <span className="block truncate text-xs font-normal text-text-muted">{member.user.email}</span>
        {state ? (
          // Under the email: the name stays readable in the narrow dropdown.
          <span className="mt-1 ui-flex">
            <Badge tone={member.state === 'unavailable' ? 'neutral' : 'outline'} className="whitespace-nowrap">
              {state}
            </Badge>
          </span>
        ) : null}
      </span>
      {busy ? <span className="sr-only">Switching…</span> : null}
    </>
  );
}

/** The signed-in account menu of the top bar (dropdown from 768px). */
export function AccountMenuDropdown({ inAdminArea }: AccountMenuProps) {
  const menu = useAccountMenu();
  const { auth } = menu;
  const { user, isAdmin, multiAccountEnabled } = auth;
  if (!user) return null;

  return (
    <DropdownMenu
      onOpenChange={(open) => {
        // Fresh state badges (a session may have ended since the list was loaded).
        if (open && multiAccountEnabled && (auth.multiAccount?.account_count ?? 0) > 0) {
          void auth.refreshAccounts().catch(() => undefined);
        }
      }}
    >
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          data-slot="account-menu-trigger"
          aria-label="Open account menu"
          className="ui-m-0 ui-inline-flex h-control-lg w-control-lg ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
        >
          <UserAvatar
            avatar={user.avatar ?? null}
            name={user.name}
            userId={user.id}
            size={32}
            decorative
          />
        </button>
      </DropdownMenuTrigger>
      {/* Bounded by the space Radix measured, so every item stays reachable on a short screen. */}
      <DropdownMenuContent
        align="end"
        collisionPadding={8}
        className="w-(--layout-sidebar-width) max-h-(--radix-dropdown-menu-content-available-height)"
      >
        {multiAccountEnabled ? (
          <>
            <DropdownMenuLabel className="normal-case tracking-normal">
              <CurrentAccountSummary privileged={menu.activeEntry?.privileged === true} />
            </DropdownMenuLabel>
            <PendingCheckInsNotice />
            {menu.others.length > 0 ? (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup aria-label="Other accounts on this browser">
                  {menu.others.map((member) => (
                    <DropdownMenuItem
                      key={member.id}
                      disabled={menu.memberDisabled(member)}
                      onSelect={() => menu.choose(member)}
                    >
                      <MemberSummary member={member} busy={auth.switchingAccountId === member.id} />
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuGroup>
              </>
            ) : null}
            {menu.limitBlocksSwitch ? (
              <DropdownMenuLabel className="normal-case tracking-normal font-normal text-text-muted">
                Remove an account to switch. This browser already holds the most accounts it can.
              </DropdownMenuLabel>
            ) : null}
            <DropdownMenuSeparator />
            <DropdownMenuItem asChild>
              <Link to={withNextParam('/accounts/add', menu.returnPath)}>
                <UserPlus aria-hidden="true" className="size-ext-16" />
                Add another account
              </Link>
            </DropdownMenuItem>
            <DropdownMenuItem asChild>
              <Link to="/accounts">
                <Users aria-hidden="true" className="size-ext-16" />
                Manage accounts
              </Link>
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem asChild>
              <Link to={ACCOUNT_PATHS.profile}>
                <Settings aria-hidden="true" className="size-ext-16" />
                Account settings
              </Link>
            </DropdownMenuItem>
          </>
        ) : (
          <>
            <DropdownMenuLabel className="normal-case tracking-normal">
              <span className="block truncate text-text-strong">{user.name}</span>
              <span className="block truncate font-normal text-text-muted">{user.email}</span>
            </DropdownMenuLabel>
            <PendingCheckInsNotice />
            <DropdownMenuSeparator />
            <DropdownMenuItem asChild>
              <Link to={ACCOUNT_PATHS.profile}>
                <UserRound aria-hidden="true" className="size-ext-16" />
                Profile
              </Link>
            </DropdownMenuItem>
          </>
        )}
        <DropdownMenuItem asChild>
          <Link to="/me">
            <Ticket aria-hidden="true" className="size-ext-16" />
            My events
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild>
          <Link to="/me/engagement">
            <Award aria-hidden="true" className="size-ext-16" />
            Community hub
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild>
          <Link to="/me/staff-events">
            <QrCode aria-hidden="true" className="size-ext-16" />
            Staff events
          </Link>
        </DropdownMenuItem>
        {isAdmin && !inAdminArea ? (
          <DropdownMenuItem asChild>
            <Link to="/admin/events">
              <Shield aria-hidden="true" className="size-ext-16" />
              Admin
            </Link>
          </DropdownMenuItem>
        ) : null}
        <ThemeMenuRadioGroup />
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={menu.signOut}>
          <LogOut aria-hidden="true" className="size-ext-16" />
          Sign out
        </DropdownMenuItem>
        {multiAccountEnabled ? (
          <DropdownMenuItem onSelect={menu.signOutAll}>
            <LogOut aria-hidden="true" className="size-ext-16" />
            Sign out of all accounts on this browser
          </DropdownMenuItem>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The signed-in part of the mobile Site menu Sheet (below 768px). */
export function AccountMenuSheetItems({ inAdminArea }: AccountMenuProps) {
  const menu = useAccountMenu();
  const { auth, location } = menu;
  const { user, isAdmin, multiAccountEnabled } = auth;
  if (!user) return null;

  return (
    <>
      {multiAccountEnabled ? (
        <section
          aria-label="Accounts on this browser"
          className="mt-4 flex flex-col gap-1 border-0 border-t border-solid border-border-hairline pt-4"
        >
          <div className="px-4 py-2 ui-text-sm">
            <CurrentAccountSummary privileged={menu.activeEntry?.privileged === true} />
          </div>
          <PendingCheckInsNotice inSheet />
          {menu.others.map((member) => (
            <SheetClose asChild key={member.id}>
              <button
                type="button"
                className={memberButtonClass}
                disabled={menu.memberDisabled(member)}
                aria-busy={auth.switchingAccountId === member.id || undefined}
                onClick={() => menu.choose(member)}
              >
                <MemberSummary member={member} busy={auth.switchingAccountId === member.id} />
              </button>
            </SheetClose>
          ))}
          {menu.limitBlocksSwitch ? (
            <p className="ui-m-0 px-4 py-2 ui-text-xs text-text-muted">
              Remove an account to switch. This browser already holds the most accounts it can.
            </p>
          ) : null}
          <SheetClose asChild>
            <Link to={withNextParam('/accounts/add', menu.returnPath)} className={mobileLinkClass}>
              <UserPlus aria-hidden="true" className="size-5" />
              Add another account
            </Link>
          </SheetClose>
          <SheetClose asChild>
            <Link
              to="/accounts"
              className={mobileLinkClass}
              aria-current={location.pathname === '/accounts' ? 'page' : undefined}
            >
              <Users aria-hidden="true" className="size-5" />
              Manage accounts
            </Link>
          </SheetClose>
        </section>
      ) : (
        <PendingCheckInsNotice inSheet />
      )}
      <SheetClose asChild>
        <Link
          to="/me"
          className={mobileLinkClass}
          aria-current={location.pathname === '/me' || location.pathname.startsWith('/me/events/') ? 'page' : undefined}
        >
          My events
        </Link>
      </SheetClose>
      <SheetClose asChild>
        <Link
          to="/me/engagement"
          className={mobileLinkClass}
          aria-current={location.pathname === '/me/engagement' ? 'page' : undefined}
        >
          Community hub
        </Link>
      </SheetClose>
      <SheetClose asChild>
        <Link
          to="/me/staff-events"
          className={mobileLinkClass}
          aria-current={location.pathname === '/me/staff-events' ? 'page' : undefined}
        >
          Staff events
        </Link>
      </SheetClose>
      <SheetClose asChild>
        <Link
          to="/me/notifications"
          className={mobileLinkClass}
          aria-current={location.pathname === '/me/notifications' ? 'page' : undefined}
        >
          Notifications
        </Link>
      </SheetClose>
      <SheetClose asChild>
        <Link
          to={ACCOUNT_PATHS.profile}
          className={mobileLinkClass}
          aria-current={isAccountPath(location.pathname) ? 'page' : undefined}
        >
          {multiAccountEnabled ? 'Account settings' : 'Profile'}
        </Link>
      </SheetClose>
      {isAdmin && !inAdminArea ? (
        <SheetClose asChild>
          <Link to="/admin/events" className={mobileLinkClass}>
            Admin
          </Link>
        </SheetClose>
      ) : null}
      <ThemeSelector label="Theme" fullWidth className="mt-4" />
      <SheetClose asChild>
        <Button variant="secondary" className="mt-4 w-full" onClick={menu.signOut}>
          <LogOut aria-hidden="true" className="size-5" />
          Sign out
        </Button>
      </SheetClose>
      {multiAccountEnabled ? (
        <SheetClose asChild>
          <Button variant="outline" className="mt-2 w-full" onClick={menu.signOutAll}>
            Sign out of all accounts on this browser
          </Button>
        </SheetClose>
      ) : null}
    </>
  );
}
