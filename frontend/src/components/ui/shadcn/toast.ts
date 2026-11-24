import type { ReactNode } from 'react';

export type ToastOptions = {
  id?: number | string;
  description?: ReactNode;
  duration?: number;
  action?: {
    label: ReactNode;
    onClick: () => void;
  };
  cancel?: {
    label: ReactNode;
    onClick?: () => void;
  };
};

export type ToastKind = 'message' | 'success' | 'info' | 'warning' | 'error' | 'loading';
export type ToastRequest = {
  id: number;
  kind: ToastKind;
  message: ReactNode;
  options?: ToastOptions;
};

export const TOAST_EVENT = 'fcaj:toast';
let nextToastId = 0;

function requestToast(kind: ToastKind, message: ReactNode, options?: ToastOptions) {
  nextToastId += 1;
  window.dispatchEvent(
    new CustomEvent<ToastRequest>(TOAST_EVENT, {
      detail: { id: nextToastId, kind, message, options },
    }),
  );
  return nextToastId;
}

export const toast = Object.assign(
  (message: ReactNode, options?: ToastOptions) => requestToast('message', message, options),
  {
    success: (message: ReactNode, options?: ToastOptions) => requestToast('success', message, options),
    info: (message: ReactNode, options?: ToastOptions) => requestToast('info', message, options),
    warning: (message: ReactNode, options?: ToastOptions) => requestToast('warning', message, options),
    error: (message: ReactNode, options?: ToastOptions) => requestToast('error', message, options),
    loading: (message: ReactNode, options?: ToastOptions) => requestToast('loading', message, options),
  },
);
