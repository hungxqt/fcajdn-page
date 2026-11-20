import type { MouseEventHandler } from 'react';
import { Link, useLocation } from 'react-router-dom';
import { cn } from '@/lib/utils';
import { adminNavGroups } from './adminNav';

interface AdminSidebarProps {
  onNavigate?: MouseEventHandler<HTMLAnchorElement>;
  labelled?: boolean;
}

export function AdminSidebar({ onNavigate, labelled = true }: AdminSidebarProps) {
  const { pathname } = useLocation();

  return (
    <nav aria-label={labelled ? 'Điều hướng quản trị' : undefined} className="ui-flex ui-flex-col ui-gap-6">
      {adminNavGroups.map((group, groupIndex) => (
        <section key={group.label} aria-labelledby={`admin-nav-group-${groupIndex}`}>
          <h2
            id={`admin-nav-group-${groupIndex}`}
            className="ui-m-0 mb-2 px-4 font-sans text-xs font-medium uppercase tracking-wider text-text-muted"
          >
            {group.label}
          </h2>
          <ul className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-1 p-0">
            {group.items.map((item) => {
              const isActive = item.match(pathname);
              const Icon = item.icon;

              return (
                <li key={item.path}>
                  <Link
                    to={item.path}
                    aria-current={isActive ? 'page' : undefined}
                    className={cn(
                      'ui-flex min-h-11 box-border ui-items-center ui-gap-3 rounded-md border border-transparent px-4 py-2 font-sans text-sm font-medium text-text-muted no-underline outline-hidden transition-colors duration-instant hover:bg-surface-hover hover:text-text-strong focus-visible:shadow-focus active:bg-action-secondary-hover active:text-text-strong motion-reduce:transition-none',
                      isActive && 'bg-action-primary text-text-inverse! hover:bg-action-primary-hover hover:text-text-inverse! active:bg-action-primary-hover active:text-text-inverse!',
                    )}
                    onClick={onNavigate}
                  >
                    <Icon aria-hidden="true" className="size-ext-16 shrink-0" strokeWidth={1.75} />
                    <span>{item.label}</span>
                  </Link>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </nav>
  );
}
