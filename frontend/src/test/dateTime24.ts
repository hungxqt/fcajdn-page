import { fireEvent, within } from '@testing-library/react';

/** Time half of DateTimeInput. The labelled element is its native date input. */
function timeInputFor(labelled: HTMLElement): HTMLInputElement {
  const input = document.getElementById(labelled.id + '-time');
  if (!(input instanceof HTMLInputElement)) throw new Error('No time input for #' + labelled.id);
  return input;
}

function periodButton(timeInput: HTMLInputElement, period: 'AM' | 'PM') {
  return within(timeInput.parentElement!).getByRole('button', { name: period });
}

/** Set a DateTimeInput from a YYYY-MM-DDTHH:mm value or an empty string. */
export function changeDateTime24(labelled: HTMLElement, value: string): void {
  const [date = '', time = ''] = value.split('T');
  const timeInput = timeInputFor(labelled);
  fireEvent.change(labelled, { target: { value: date } });
  if (!time) {
    fireEvent.change(timeInput, { target: { value: '' } });
    return;
  }
  const hour = Number(time.slice(0, 2));
  const displayed = String(hour % 12 || 12).padStart(2, '0') + time.slice(2, 5);
  fireEvent.change(timeInput, { target: { value: displayed } });
  fireEvent.click(periodButton(timeInput, hour < 12 ? 'AM' : 'PM'));
}

/** Read the YYYY-MM-DDTHH:mm value shown by a DateTimeInput. */
export function dateTime24Value(labelled: HTMLElement): string {
  const date = (labelled as HTMLInputElement).value;
  const timeInput = timeInputFor(labelled);
  if (!date && !timeInput.value) return '';
  const [hour, minutes] = timeInput.value.split(':');
  const afternoon = periodButton(timeInput, 'PM').getAttribute('aria-pressed') === 'true';
  const morning = periodButton(timeInput, 'AM').getAttribute('aria-pressed') === 'true';
  if (!date || !minutes || (!morning && !afternoon)) return date + 'T';
  const hour24 = Number(hour) % 12 + (afternoon ? 12 : 0);
  return date + 'T' + String(hour24).padStart(2, '0') + ':' + minutes;
}
