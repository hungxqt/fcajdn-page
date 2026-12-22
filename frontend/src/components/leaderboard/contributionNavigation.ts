import type { MouseEvent } from 'react';
import type { NavigateFunction } from 'react-router-dom';
import { lazyNamedWithPreload } from '../../lib/lazyRoute';
import { runWithViewTransition } from '../../lib/viewTransitions';

/** How long a click waits for the contribution page chunk before navigating without a transition. */
export const PRELOAD_WAIT_MS = 300;

export const PAGE_HEADING_SELECTOR = '[data-page-heading]';

/** Route state the contribution page reads for its loading header and heading focus. */
export interface ContributionNavigationState {
  memberName?: string;
  focusHeading?: boolean;
}

/**
 * /members/:memberId/contributions route component (`lazyNamedWithPreload`): the board preloads
 * the chunk on hover, focus or touch, so its page transition never captures the Suspense fallback.
 */
export const memberContributionsPageRoute = lazyNamedWithPreload(
  () => import('../../pages/public/MemberContributionsPage'),
  'MemberContributionsPage',
);

export const MemberContributionsPage = memberContributionsPageRoute.Component;

/** Imports the contribution page chunk once. Safe to call on every hover, focus or touch. */
export function preloadContributionPage(): Promise<unknown> {
  return memberContributionsPageRoute.preload();
}

function prefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

function supportsViewTransition(): boolean {
  return (
    typeof document !== 'undefined' &&
    typeof (document as Document & { startViewTransition?: unknown }).startViewTransition ===
      'function'
  );
}

function waitForPreload(ms: number): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const timer = window.setTimeout(() => resolve(false), ms);
    preloadContributionPage().then(
      () => {
        window.clearTimeout(timer);
        resolve(true);
      },
      () => {
        window.clearTimeout(timer);
        resolve(false);
      },
    );
  });
}

/**
 * Opens a member's contribution page with the short root cross-fade (ADR-056 motion 3).
 *
 * `data-page-transition` is set on `<html>` for the duration and always removed in `.finally()`.
 * The transition runs only when the browser supports it, reduced motion is off, no ink spread
 * is running (`data-theme-transition`) and the page chunk is loaded within 300 ms. On that path
 * the navigation is flushed synchronously (R3-1), so the transition captures the page skeleton
 * instead of the Suspense fallback. Every other path calls plain `navigate`.
 */
export function navigateToContributions(
  navigate: NavigateFunction,
  href: string,
  memberName: string,
): Promise<void> {
  const root = document.documentElement;
  const state: ContributionNavigationState = { memberName, focusHeading: true };
  const plainNavigate = () => {
    void navigate(href, { state });
  };

  root.dataset.pageTransition = '';

  const skip =
    root.hasAttribute('data-theme-transition') || prefersReducedMotion() || !supportsViewTransition();

  const run: Promise<void> = skip
    ? new Promise<void>((resolve) => {
        plainNavigate();
        resolve();
      })
    : waitForPreload(PRELOAD_WAIT_MS).then((ready) => {
        if (!ready || root.hasAttribute('data-theme-transition')) {
          plainNavigate();
          return undefined;
        }
        return runWithViewTransition(
          () => {
            void navigate(href, { state, flushSync: true });
          },
          { focusSelector: PAGE_HEADING_SELECTOR },
        );
      });

  return run.finally(() => {
    delete root.dataset.pageTransition;
  });
}

/**
 * Click handler for a podium card or ranking row link. Modified and non-primary clicks keep
 * native link behaviour (new tab, context menu).
 */
export function handleContributionLinkClick(
  event: MouseEvent<HTMLAnchorElement>,
  navigate: NavigateFunction,
  href: string,
  memberName: string,
): void {
  if (
    event.defaultPrevented ||
    event.button !== 0 ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  ) {
    return;
  }
  event.preventDefault();
  void navigateToContributions(navigate, href, memberName);
}
