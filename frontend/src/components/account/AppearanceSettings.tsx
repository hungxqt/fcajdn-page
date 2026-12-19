import { ThemeSelector } from '../theme/ThemeSelector';
import { Card } from '../ui/Card';

/** Settings > Appearance: the theme choice, stored in this browser only (no account sync). */
export function AppearanceSettings() {
  return (
    <Card id="appearance">
      <h2
        id="appearance-theme-title"
        className="ui-m-0 ui-mb-3 text-lg font-semibold leading-heading text-text-strong"
      >
        Theme
      </h2>
      <ThemeSelector labelledBy="appearance-theme-title" describedBy="appearance-theme-note" />
      <p id="appearance-theme-note" className="ui-m-0 ui-mt-3 text-sm text-text-muted">
        Saved in this browser. System follows your device setting.
      </p>
    </Card>
  );
}
