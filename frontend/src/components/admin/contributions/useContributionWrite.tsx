import { useCallback, useRef, useState, type ReactNode } from "react";
import { useLocation } from "react-router-dom";
import { ApiError } from "../../../lib/api";
import {
  extractFieldErrors,
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from "../../../lib/errors";
import { StepUpModal } from "../../account/StepUpModal";

/** A UUID v4 for the `idempotency_key` of one write dialog. */
export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

/** The outcome of one write: the response, or the error the dialog already shows. */
export interface WriteResult<T> {
  value?: T;
  error?: unknown;
}

export interface ContributionWrite {
  /** Created when the dialog opens (the hook mounts) and reused on every retry. */
  idempotencyKey: string;
  submitting: boolean;
  error: string | null;
  errorCode: string | null;
  apiError: ApiError | null;
  fieldErrors: Record<string, string>;
  /**
   * Send the write. On `403 step_up_required` the step-up modal opens; once verified, the same
   * request (same idempotency key) is sent again and the proof travels in the step-up cookie.
   */
  run: <T>(send: (idempotencyKey: string) => Promise<T>) => Promise<WriteResult<T>>;
  clearError: () => void;
  /** Render inside the dialog. */
  stepUpElement: ReactNode;
}

/**
 * Shared state of an admin contribution write dialog (design 4.13 Admin page): the idempotency
 * key, the step-up retry with `googleRedirectAfter` set to the current admin URL, and the error.
 */
export function useContributionWrite(): ContributionWrite {
  const location = useLocation();
  const [idempotencyKey] = useState(newIdempotencyKey);
  const [submitting, setSubmitting] = useState(false);
  const [apiError, setApiError] = useState<ApiError | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [stepUp, setStepUp] = useState<StepUpRequiredDetails | null>(null);
  const retryRef = useRef<{ retry: () => Promise<void>; cancel: () => void } | null>(null);

  const clearError = useCallback(() => {
    setError(null);
    setApiError(null);
    setFieldErrors({});
  }, []);

  const run = useCallback(
    async <T,>(send: (key: string) => Promise<T>): Promise<WriteResult<T>> => {
      const attempt = async (afterStepUp: boolean): Promise<WriteResult<T>> => {
        setSubmitting(true);
        setError(null);
        setApiError(null);
        setFieldErrors({});
        try {
          return { value: await send(idempotencyKey) };
        } catch (err) {
          const details = parseStepUpRequiredError(err);
          if (details && !afterStepUp) {
            return await new Promise<WriteResult<T>>((resolve) => {
              retryRef.current = {
                retry: async () => {
                  resolve(await attempt(true));
                },
                cancel: () => resolve({ error: err }),
              };
              setStepUp(details);
            });
          }
          setApiError(err instanceof ApiError ? err : null);
          setFieldErrors(extractFieldErrors(err));
          setError(getFriendlyErrorMessage(err));
          return { error: err };
        } finally {
          setSubmitting(false);
        }
      };
      return attempt(false);
    },
    [idempotencyKey],
  );

  const stepUpElement = stepUp ? (
    <StepUpModal
      open
      action={stepUp.action}
      allowedMethods={stepUp.allowedMethods}
      googleRedirectAfter={`${location.pathname}${location.search}`}
      onClose={() => {
        setStepUp(null);
        const pending = retryRef.current;
        retryRef.current = null;
        setError("Identity check canceled. Nothing was saved.");
        pending?.cancel();
      }}
      onVerified={async () => {
        setStepUp(null);
        const pending = retryRef.current;
        retryRef.current = null;
        await pending?.retry();
      }}
    />
  ) : null;

  return {
    idempotencyKey,
    submitting,
    error,
    errorCode: apiError?.code ?? null,
    apiError,
    fieldErrors,
    run,
    clearError,
    stepUpElement,
  };
}

/** Help text under every write dialog (design 4.13: the Google step-up leaves the page). */
export const STEP_UP_HELP =
  "Saving asks you to confirm your identity. If you confirm with Google, you return to this page: open the dialog again and save once more. Nothing is saved before that.";
