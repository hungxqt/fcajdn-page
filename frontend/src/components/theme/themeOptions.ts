import { Monitor, Moon, Sun, type LucideIcon } from 'lucide-react';
import type { MouseEvent } from 'react';
import type { ThemePreference } from '@/lib/theme/themePreference';
import type { ThemeTransitionOrigin } from '@/lib/theme/themeTransition';

export interface ThemeOption {
  value: ThemePreference;
  label: string;
  Icon: LucideIcon;
}

export const THEME_OPTIONS: readonly ThemeOption[] = [
  { value: 'system', label: 'System', Icon: Monitor },
  { value: 'light', label: 'Light', Icon: Sun },
  { value: 'ink', label: 'Ink', Icon: Moon },
];

/** Center of an element, the ink origin for keyboard activation. */
export function centerOf(element: Element): ThemeTransitionOrigin {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}

/** The pointer position of a click, or the control's center when the keyboard activated it (detail 0). */
export function clickOrigin(event: MouseEvent<Element>): ThemeTransitionOrigin {
  return event.detail > 0 ? { x: event.clientX, y: event.clientY } : centerOf(event.currentTarget);
}
