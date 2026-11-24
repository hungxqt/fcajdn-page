import type { DetailedHTMLProps, HTMLAttributes } from 'react';

export interface UiCardElementProps extends HTMLAttributes<HTMLElement> {
  variant?: 'default' | 'muted' | 'highlight';
  interactive?: boolean;
}

export interface UiToggleElementProps extends HTMLAttributes<HTMLElement> {
  checked?: boolean;
  disabled?: boolean;
  label?: string;
}

export interface UiFormControlElementProps extends HTMLAttributes<HTMLElement> {
  label?: string;
  hint?: string;
  error?: string;
  required?: boolean;
}

declare module 'react' {
  namespace JSX {
    interface IntrinsicElements {
      'ui-card': DetailedHTMLProps<UiCardElementProps, HTMLElement>;
      'ui-toggle': DetailedHTMLProps<UiToggleElementProps, HTMLElement>;
      'ui-form-control': DetailedHTMLProps<UiFormControlElementProps, HTMLElement>;
    }
  }
}
