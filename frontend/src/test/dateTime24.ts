import { fireEvent } from '@testing-library/react';

/** Time half of a `DateTime24Input`; `labelled` is the date input found by its label. */
function timeInputFor(labelled: HTMLElement): HTMLInputElement {
  const el = document.getElementById(`${labelled.id}-time`);
  if (!(el instanceof HTMLInputElement)) throw new Error(`no 24h time input for #${labelled.id}`);
  return el;
}

/** Type a `YYYY-MM-DDTHH:mm` value (or `''`) into a 24-hour date + time field. */
export function changeDateTime24(labelled: HTMLElement, value: string): void {
  const [date = '', time = ''] = value.split('T');
  fireEvent.change(labelled, { target: { value: date } });
  fireEvent.change(timeInputFor(labelled), { target: { value: time.slice(0, 5) } });
}

/** `YYYY-MM-DDTHH:mm` currently shown by a 24-hour date + time field. */
export function dateTime24Value(labelled: HTMLElement): string {
  const date = (labelled as HTMLInputElement).value;
  const time = timeInputFor(labelled).value;
  return date || time ? `${date}T${time}` : '';
}
