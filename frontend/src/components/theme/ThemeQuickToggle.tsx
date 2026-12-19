import { Moon } from 'lucide-react';
import { useTheme } from '@/hooks/useTheme';
import { cn } from '@/lib/utils';
import { clickOrigin } from './themeOptions';

/**
 * Header shortcut from 1024px up (plan D3): flips the rendered theme between Light and Ink. A
 * flip to the OS's own scheme returns to System instead of pinning it; any other flip is stored
 * as an explicit choice. The full System / Light / Ink choice lives in the account menu, the
 * Site menu and Settings > Appearance.
 */
export function ThemeQuickToggle() {
  const { resolvedTheme, inkEnabled, toggleInkTheme } = useTheme();
  if (!inkEnabled) return null;
  const ink = resolvedTheme === 'ink';
  return (
    <button
      type="button"
      data-slot="theme-quick-toggle"
      aria-label="Ink theme"
      aria-pressed={ink}
      className="hidden lg:inline-flex ui-m-0 h-control-lg w-control-lg shrink-0 ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none"
      onClick={(event) => toggleInkTheme({ origin: clickOrigin(event) })}
    >
      <Moon aria-hidden="true" className={cn('size-5', ink && 'fill-current')} />
    </button>
  );
}
