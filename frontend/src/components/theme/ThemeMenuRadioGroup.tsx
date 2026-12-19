import { useId, useRef } from 'react';
import {
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
} from '@/components/ui/shadcn/dropdown-menu';
import { useTheme } from '@/hooks/useTheme';
import { centerOf, THEME_OPTIONS } from './themeOptions';

/** A pointer-up older than this is not the gesture that selected the item. */
const POINTER_ORIGIN_MAX_AGE_MS = 1000;

/**
 * The "Theme" radio group of the account menu, with its own leading separator so nothing is
 * left behind when Ink is disabled. The menu stays open on selection, so the ink spreads from
 * the chosen item across the page and the menu.
 */
export function ThemeMenuRadioGroup() {
  const { preference, inkEnabled, setPreference } = useTheme();
  const labelId = useId();
  const pointer = useRef<{ x: number; y: number; at: number } | null>(null);
  if (!inkEnabled) return null;

  return (
    <>
      <DropdownMenuSeparator />
      <DropdownMenuLabel id={labelId}>Theme</DropdownMenuLabel>
      <DropdownMenuRadioGroup value={preference} aria-labelledby={labelId}>
        {THEME_OPTIONS.map(({ value, label, Icon }) => (
          <DropdownMenuRadioItem
            key={value}
            value={value}
            onPointerUp={(event) => {
              pointer.current = { x: event.clientX, y: event.clientY, at: event.timeStamp };
            }}
            onSelect={(event) => {
              event.preventDefault();
              const last = pointer.current;
              pointer.current = null;
              const fromPointer = last !== null && event.timeStamp - last.at < POINTER_ORIGIN_MAX_AGE_MS;
              const item = event.currentTarget instanceof Element ? event.currentTarget : null;
              const origin = fromPointer ? { x: last.x, y: last.y } : item ? centerOf(item) : undefined;
              setPreference(value, { origin });
            }}
          >
            <Icon aria-hidden="true" className="size-ext-16" />
            {label}
          </DropdownMenuRadioItem>
        ))}
      </DropdownMenuRadioGroup>
    </>
  );
}
