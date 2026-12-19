import { useId, useRef, type KeyboardEvent } from 'react';
import { useTheme } from '@/hooks/useTheme';
import type { ThemeTransitionOrigin } from '@/lib/theme/themeTransition';
import { cn } from '@/lib/utils';
import { centerOf, clickOrigin, THEME_OPTIONS } from './themeOptions';

const optionClass =
  'ui-m-0 ui-inline-flex min-h-8 box-border ui-items-center ui-justify-center ui-gap-2 rounded-lg border border-solid border-transparent bg-transparent px-4 py-2 font-inherit ui-text-sm ui-font-medium text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-hover hover:text-text-strong focus-visible:shadow-focus active:bg-surface-hover aria-checked:border-border-default aria-checked:bg-surface-base aria-checked:text-text-strong disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none';

export interface ThemeSelectorProps {
  className?: string;
  /** Visible caption above the options (Site menu sheet). */
  label?: string;
  /** Id of a visible label elsewhere. Without it or label, the group is named "Theme". */
  labelledBy?: string;
  describedBy?: string;
  /** Stretch the options across the container (Site menu sheet). */
  fullWidth?: boolean;
}

/**
 * System / Light / Ink as a radio group of pills: one tab stop (roving tabindex), arrow keys,
 * Home and End move and select. Hidden when Ink is disabled.
 */
export function ThemeSelector({ className, label, labelledBy, describedBy, fullWidth = false }: ThemeSelectorProps) {
  const { preference, inkEnabled, setPreference } = useTheme();
  const radios = useRef<Array<HTMLButtonElement | null>>([]);
  const captionId = useId();
  if (!inkEnabled) return null;

  const checkedIndex = Math.max(
    0,
    THEME_OPTIONS.findIndex((option) => option.value === preference),
  );
  const choose = (index: number, origin: ThemeTransitionOrigin) => {
    setPreference(THEME_OPTIONS[index].value, { origin });
  };
  const moveTo = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const last = THEME_OPTIONS.length - 1;
    let next: number;
    switch (event.key) {
      case 'ArrowRight':
      case 'ArrowDown':
        next = index === last ? 0 : index + 1;
        break;
      case 'ArrowLeft':
      case 'ArrowUp':
        next = index === 0 ? last : index - 1;
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = last;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = radios.current[next];
    if (!target) return;
    target.focus();
    choose(next, centerOf(target));
  };

  const nameId = label ? captionId : labelledBy;
  const group = (
    <div
      role="radiogroup"
      aria-label={nameId ? undefined : 'Theme'}
      aria-labelledby={nameId}
      aria-describedby={describedBy}
      data-slot="theme-selector"
      className={cn(
        'box-border ui-items-center ui-gap-1 rounded-lg bg-surface-muted p-1',
        fullWidth ? 'ui-flex' : 'ui-inline-flex',
        !label && className,
      )}
    >
      {THEME_OPTIONS.map(({ value, label: optionLabel, Icon }, index) => {
        const checked = index === checkedIndex;
        return (
          <button
            key={value}
            ref={(element) => {
              radios.current[index] = element;
            }}
            type="button"
            role="radio"
            aria-checked={checked}
            tabIndex={checked ? 0 : -1}
            data-slot="theme-option"
            className={cn(optionClass, fullWidth && 'ui-flex-1')}
            onClick={(event) => choose(index, clickOrigin(event))}
            onKeyDown={(event) => moveTo(event, index)}
          >
            <Icon aria-hidden="true" className="size-ext-16 shrink-0" />
            {optionLabel}
          </button>
        );
      })}
    </div>
  );
  if (!label) return group;
  return (
    <div className={cn('ui-flex-col ui-gap-2', className)}>
      <span id={captionId} className="px-4 ui-text-xs ui-font-semibold text-text-muted">
        {label}
      </span>
      {group}
    </div>
  );
}
