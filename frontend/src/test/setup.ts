import '@testing-library/jest-dom/vitest';
import { configure } from '@testing-library/react';
import { afterEach } from 'vitest';
import { resetAccountContextForTests } from '../lib/accountContext';
import { resetRequestIdentityForTests } from '../lib/requestIdentity';

// Routes are code-split with React.lazy (Phase 7). The first dynamic import of a
// route chunk in jsdom can take longer than Testing Library's 1s default, so
// findBy*/waitFor get more time. Assertions are unchanged.
configure({ asyncUtilTimeout: 10000 });

// Each test is a fresh page instance for the tab identity (ADR-multi-account 3.9.1).
afterEach(() => {
  resetAccountContextForTests();
  resetRequestIdentityForTests();
});

if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

if (
  typeof HTMLDialogElement !== 'undefined' &&
  typeof HTMLDialogElement.prototype.showModal !== 'function'
) {
  HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) {
    this.setAttribute('open', '');
  };
  HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) {
    this.removeAttribute('open');
  };
}
