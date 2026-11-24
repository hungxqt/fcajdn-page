import { UiCardElement } from './ui-card';
import { UiToggleElement } from './ui-toggle';
import { UiFormControlElement } from './ui-form-control';

export { UiCardElement, UiToggleElement, UiFormControlElement };

let registered = false;

export function registerWave5WebComponents(): void {
  if (registered || typeof window === 'undefined' || typeof customElements === 'undefined') {
    return;
  }
  registered = true;
  if (!customElements.get('ui-card')) {
    customElements.define('ui-card', UiCardElement);
  }
  if (!customElements.get('ui-toggle')) {
    customElements.define('ui-toggle', UiToggleElement);
  }
  if (!customElements.get('ui-form-control')) {
    customElements.define('ui-form-control', UiFormControlElement);
  }
}
