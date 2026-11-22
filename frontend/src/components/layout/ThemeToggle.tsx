import { Monitor, Moon, Sun } from 'lucide-react';
import { useTheme } from '../../context/ThemeContext';
import { useI18n } from '../../i18n/I18nContext';
import type { ThemePreference } from '../../lib/themeInit';

export function ThemeToggle({ variant = 'compact' }: { variant?: 'compact' | 'drawer' }) {
  const { preference, setPreference } = useTheme();
  const { t } = useI18n();

  const options: Array<{
    value: ThemePreference;
    label: string;
    Icon: typeof Monitor;
  }> = [
    { value: 'system', label: t('theme.system'), Icon: Monitor },
    { value: 'light', label: t('theme.light'), Icon: Sun },
    { value: 'dark', label: t('theme.dark'), Icon: Moon },
  ];

  return (
    <div
      className={variant === 'drawer' ? 'segmented-toggle segmented-toggle--drawer' : 'segmented-toggle'}
      role="group"
      aria-label={t('theme.label')}
    >
      {options.map(({ value, label, Icon }) => {
        const active = preference === value;
        return (
          <button
            key={value}
            type="button"
            className={active ? 'segmented-toggle-btn active' : 'segmented-toggle-btn'}
            aria-pressed={active}
            aria-label={label}
            title={label}
            onClick={() => setPreference(value)}
          >
            <Icon size={14} aria-hidden="true" />
            {variant === 'drawer' ? <span>{label}</span> : null}
          </button>
        );
      })}
    </div>
  );
}
