import { useI18n } from '../../i18n/I18nContext';
import type { Locale } from '../../i18n/types';

export function LocaleSwitcher({ variant = 'compact' }: { variant?: 'compact' | 'drawer' }) {
  const { locale, setLocale, t } = useI18n();

  const options: Array<{ value: Locale; short: string; full: string }> = [
    { value: 'vi', short: t('locale.vi'), full: t('locale.viName') },
    { value: 'en', short: t('locale.en'), full: t('locale.enName') },
  ];

  return (
    <div
      className={variant === 'drawer' ? 'segmented-toggle segmented-toggle--drawer' : 'segmented-toggle'}
      role="group"
      aria-label={t('locale.label')}
    >
      {options.map(({ value, short, full }) => {
        const active = locale === value;
        return (
          <button
            key={value}
            type="button"
            className={active ? 'segmented-toggle-btn active' : 'segmented-toggle-btn'}
            aria-pressed={active}
            aria-label={full}
            title={full}
            onClick={() => setLocale(value)}
          >
            <span>{variant === 'drawer' ? full : short}</span>
          </button>
        );
      })}
    </div>
  );
}
