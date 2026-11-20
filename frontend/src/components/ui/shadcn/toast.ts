import type { ReactNode } from 'react';
import type { ExternalToast } from 'sonner';

export type ToastKind = 'message' | 'success' | 'info' | 'warning' | 'error' | 'loading';
export type ToastRequest = {
  id: number;
  kind: ToastKind;
  message: ReactNode;
  options?: ExternalToast;
};

export const TOAST_EVENT = 'fcaj:toast';
let nextToastId = 0;

function requestToast(kind: ToastKind, message: ReactNode, options?: ExternalToast) {
  nextToastId += 1;
  window.dispatchEvent(
    new CustomEvent<ToastRequest>(TOAST_EVENT, {
      detail: { id: nextToastId, kind, message, options },
    }),
  );
  return nextToastId;
}

export const toast = Object.assign(
  (message: ReactNode, options?: ExternalToast) => requestToast('message', message, options),
  {
    success: (message: ReactNode, options?: ExternalToast) => requestToast('success', message, options),
    info: (message: ReactNode, options?: ExternalToast) => requestToast('info', message, options),
    warning: (message: ReactNode, options?: ExternalToast) => requestToast('warning', message, options),
    error: (message: ReactNode, options?: ExternalToast) => requestToast('error', message, options),
    loading: (message: ReactNode, options?: ExternalToast) => requestToast('loading', message, options),
  },
);
