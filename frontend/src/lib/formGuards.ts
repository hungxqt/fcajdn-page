import type { KeyboardEvent as ReactKeyboardEvent } from 'react';
import {
  classifyAuthFailure,
  getFriendlyErrorMessage,
  getRateLimitRetrySeconds,
} from './errors';
import { ApiError } from './apiError';

export function isImeComposingKeyEvent(event: ReactKeyboardEvent<HTMLElement>): boolean {
  return Boolean(event.nativeEvent.isComposing || event.keyCode === 229);
}

export function createClientAttemptId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `attempt-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

export function guardImeEnterSubmit(event: ReactKeyboardEvent<HTMLFormElement>): void {
  if (event.key === 'Enter' && isImeComposingKeyEvent(event)) {
    event.preventDefault();
  }
}

export interface AuthErrorPresentation {
  tone: 'warning' | 'destructive';
  message: string;
  retryAfterSeconds: number | null;
  isUncertainOutcome: boolean;
}

export function presentAuthError(err: unknown): AuthErrorPresentation {
  const retryAfterSeconds = getRateLimitRetrySeconds(err);
  if (err instanceof ApiError && err.code === 'auth_outcome_uncertain') {
    return {
      tone: 'warning',
      message: err.description,
      retryAfterSeconds: null,
      isUncertainOutcome: true,
    };
  }
  const kind = classifyAuthFailure(err);
  if (kind === 'rate_limited') {
    return {
      tone: 'warning',
      message: getFriendlyErrorMessage(err),
      retryAfterSeconds: retryAfterSeconds ?? 6,
      isUncertainOutcome: false,
    };
  }
  if (kind === 'network_unavailable' || kind === 'timeout') {
    return {
      tone: 'warning',
      message: getFriendlyErrorMessage(err),
      retryAfterSeconds: null,
      isUncertainOutcome: false,
    };
  }
  return {
    tone: 'destructive',
    message: getFriendlyErrorMessage(err),
    retryAfterSeconds: null,
    isUncertainOutcome: false,
  };
}
