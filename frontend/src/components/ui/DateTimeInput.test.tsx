import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { expect, it } from 'vitest';
import { DateTimeInput } from './DateTimeInput';

const date = '2026-11-30';

function setup(initialValue = date + 'T00:00') {
  const user = userEvent.setup();
  function ControlledInput() {
    const [value, setValue] = useState(initialValue);
    return (
      <>
        <DateTimeInput id="starts-at" value={value} onChange={(event) => setValue(event.target.value)} aria-label="Start date" />
        <output data-testid="date-time">{value}</output>
      </>
    );
  }

  render(<ControlledInput />);
  return {
    user,
    time: screen.getByRole<HTMLInputElement>('textbox', { name: 'Time (hh:mm)' }),
    am: screen.getByRole('button', { name: 'AM' }),
    pm: screen.getByRole('button', { name: 'PM' }),
    output: screen.getByTestId('date-time'),
  };
}

it('stacks in narrow containers and keeps time and its period together', () => {
  const { time, am, pm } = setup(date + 'T23:59');
  const nativeDate = screen.getByLabelText('Start date');
  const grid = nativeDate.parentElement;
  const group = screen.getByRole('group', { name: 'AM or PM' });
  expect(grid?.parentElement).toHaveClass('@container/date-time');
  expect(grid).toHaveClass('grid-cols-1', '@min-[26rem]/date-time:grid-cols-[minmax(0,1fr)_auto]');
  expect(grid).toHaveClass('ui-gap-2');
  expect(time.parentElement).toHaveClass('ui-gap-2');
  for (const input of [nativeDate, time]) {
    expect(input).toHaveClass('px-4');
    expect(input.className.split(/\s+/).filter((name) => /(?:^|:)px-/.test(name))).toEqual(['px-4']);
  }
  expect(grid?.firstElementChild).toBe(nativeDate);
  expect(grid?.lastElementChild).toBe(time.parentElement);
  expect(group.parentElement).toBe(time.parentElement);
  expect(within(group).getAllByRole('button')).toEqual([am, pm]);
  for (const button of [am, pm]) {
    expect(button).toHaveAttribute('type', 'button');
    expect(button).toHaveAttribute('data-slot', 'toggle');
    expect(button).toHaveClass('min-h-control-lg', 'w-control-lg');
  }
  expect(nativeDate).toHaveValue(date);
  expect(time).toHaveValue('11:59');
});

it('inserts the colon during numeric entry and sets AM on the first digit', async () => {
  const { user, time, am, pm, output } = setup(date + 'T');
  expect(am).toHaveAttribute('aria-pressed', 'false');
  expect(pm).toHaveAttribute('aria-pressed', 'false');
  expect(time).toHaveAttribute('inputmode', 'numeric');

  await user.click(time);
  for (const [digit, value] of [['0', '0'], ['8', '08'], ['4', '08:4'], ['5', '08:45']]) {
    await user.keyboard(digit);
    expect(time).toHaveValue(value);
    expect(time.selectionStart).toBe(value.length);
    expect(am).toHaveAttribute('aria-pressed', 'true');
  }
  expect(output).toHaveTextContent(date + 'T08:45');
});

it('starts empty, retains an explicit period while typing, and clears it with the time', async () => {
  const { user, time, am, pm, output } = setup('');
  expect(time).toHaveValue('');
  expect(am).toHaveAttribute('aria-pressed', 'false');
  expect(pm).toHaveAttribute('aria-pressed', 'false');
  await user.click(pm);
  expect(pm).toHaveAttribute('aria-pressed', 'true');
  expect(output).toBeEmptyDOMElement();
  await user.type(time, '145');
  expect(time).toHaveValue('14:5');
  expect(output).toHaveTextContent(/^T$/);
  await user.clear(time);
  expect(am).toHaveAttribute('aria-pressed', 'false');
  expect(pm).toHaveAttribute('aria-pressed', 'false');
  expect(output).toBeEmptyDOMElement();
});

it('selects exactly one period with clicks, keyboard shortcuts, Space, and Enter', async () => {
  const { user, time, am, pm, output } = setup(date + 'T12:15');
  await user.click(am);
  expect(am).toHaveAttribute('aria-pressed', 'true');
  expect(pm).toHaveAttribute('aria-pressed', 'false');
  expect(output).toHaveTextContent(date + 'T00:15');

  await user.click(time);
  await user.keyboard('p');
  expect(pm).toHaveAttribute('aria-pressed', 'true');
  expect(am).toHaveAttribute('aria-pressed', 'false');
  expect(output).toHaveTextContent(date + 'T12:15');
  await user.keyboard('A');
  expect(am).toHaveAttribute('aria-pressed', 'true');
  expect(time).toHaveValue('12:15');

  await user.tab();
  expect(am).toHaveFocus();
  await user.tab();
  expect(pm).toHaveFocus();
  await user.keyboard(' ');
  expect(output).toHaveTextContent(date + 'T12:15');
  await user.tab({ shift: true });
  await user.keyboard('{Enter}');
  expect(output).toHaveTextContent(date + 'T00:15');
});

it.each([
  ['00:15', '12:15', 'AM', '12:15'],
  ['12:15', '12:15', 'PM', '00:15'],
  ['13:45', '01:45', 'PM', '01:45'],
  ['23:45', '11:45', 'PM', '11:45'],
])('loads and round-trips %s with the expected period', async (stored, shown, period, opposite) => {
  const { user, time, am, pm, output } = setup(date + 'T' + stored);
  const selected = period === 'AM' ? am : pm;
  await user.click(time);
  await user.tab();
  expect(time).toHaveValue(shown);
  expect(selected).toHaveAttribute('aria-pressed', 'true');
  expect(output).toHaveTextContent(date + 'T' + stored);
  await user.click(period === 'AM' ? pm : am);
  expect(output).toHaveTextContent(date + 'T' + opposite);
  await user.click(selected);
  expect(output).toHaveTextContent(date + 'T' + stored);
});

it('accepts an explicit separator and drops other characters and repeated separators', async () => {
  const { user, time, output } = setup();
  await user.clear(time);
  await user.keyboard('x8::4.5Z');
  await user.tab();
  expect(time).toHaveValue('08:45');
  expect(output).toHaveTextContent(date + 'T08:45');
});

it.each([
  ['08:45', '08:45', '08:45'],
  ['845', '08:45', '08:45'],
  ['8.45', '08:45', '08:45'],
  ['08x::4.5', '08:45', '08:45'],
  ['145', '01:45', '01:45'],
  ['13:45', '01:45', '13:45'],
  ['1345', '01:45', '13:45'],
  ['1:45pm', '01:45', '13:45'],
  ['12:15 aM', '12:15', '00:15'],
  ['00:15', '12:15', '00:15'],
  ['23:15', '11:15', '23:15'],
])('pastes %s as a complete time', async (pasted, shown, stored) => {
  const { user, time, am, pm, output } = setup();
  await user.click(time);
  time.select();
  await user.paste(pasted);
  await user.tab();
  expect(time).toHaveValue(shown);
  expect(Number(stored.slice(0, 2)) >= 12 ? pm : am).toHaveAttribute('aria-pressed', 'true');
  expect(output).toHaveTextContent(date + 'T' + stored);
});

it.each([
  ['00:15', '12:15', 'AM'],
  ['13:45', '01:45', 'PM'],
  ['23:45', '11:45', 'PM'],
])('keeps typed %s invalid until it can be normalized on blur', async (typed, shown, period) => {
  const { user, time, am, pm, output } = setup();
  await user.clear(time);
  const hourEntry = typed.startsWith('2') ? typed.slice(0, 3) : typed.slice(0, 2);
  await user.keyboard(hourEntry);
  expect(time).toHaveAttribute('aria-invalid', 'true');
  await user.keyboard(typed.slice(hourEntry.length));
  expect(time).toHaveValue(typed);
  expect(output).toHaveTextContent(new RegExp(date + 'T$'));
  await user.tab();
  expect(time).toHaveValue(shown);
  expect(time).not.toHaveAttribute('aria-invalid', 'true');
  expect(period === 'AM' ? am : pm).toHaveAttribute('aria-pressed', 'true');
  expect(output).toHaveTextContent(date + 'T' + typed);
});

it('accepts a period suffix during typing', async () => {
  const { user, time, pm, output } = setup();
  await user.clear(time);
  await user.keyboard('1:45pm');
  await user.tab();
  expect(time).toHaveValue('01:45');
  expect(pm).toHaveAttribute('aria-pressed', 'true');
  expect(output).toHaveTextContent(date + 'T13:45');
});

it.each(['2', '9'])('expands %s and lets Backspace remove the trailing separator', async (digit) => {
  const { user, time, am, pm } = setup();
  await user.clear(time);
  await user.keyboard(digit);
  expect(time).toHaveValue('0' + digit + ':');
  expect(time.selectionStart).toBe(3);
  await user.keyboard('{Backspace}');
  expect(time).toHaveValue('0' + digit);
  await user.keyboard('{Backspace}{Backspace}');
  expect(time).toHaveValue('');
  expect(am).toHaveAttribute('aria-pressed', 'false');
  expect(pm).toHaveAttribute('aria-pressed', 'false');
});


it.each([
  ['2500', '25:00'],
  ['1269', '12:69'],
])('keeps a pasted invalid time %s visible and unsent', async (pasted, shown) => {
  const { user, time, output } = setup();
  await user.click(time);
  time.select();
  await user.paste(pasted);
  await user.tab();
  expect(time).toHaveValue(shown);
  expect(time).toHaveAttribute('aria-invalid', 'true');
  expect(output).toHaveTextContent(new RegExp(date + 'T$'));
});

it('treats a leading 2 followed by two minute digits as a 12-hour time', async () => {
  const { user, time, output } = setup();
  await user.clear(time);
  await user.keyboard('245');
  await user.tab();
  expect(time).toHaveValue('02:45');
  expect(output).toHaveTextContent(date + 'T02:45');
});

it('moves back past the auto colon and preserves the minutes when editing the hour', async () => {
  const { user, time, output } = setup();
  await user.clear(time);
  await user.keyboard('0845{ArrowLeft}{ArrowLeft}{Backspace}');
  expect(time).toHaveValue('08:45');
  expect(time.selectionStart).toBe(2);
  await user.keyboard('{Backspace}9');
  expect(time).toHaveValue('09:45');
  expect(time.selectionStart).toBe(2);
  expect(output).toHaveTextContent(date + 'T09:45');
});

it.each(['25:00', '12:69'])('keeps the invalid time %s visible and excludes it from the submitted value', async (value) => {
  const { user, time, output } = setup();
  await user.clear(time);
  await user.keyboard(value);
  expect(time).toHaveValue(value);
  expect(time).toHaveAttribute('aria-invalid', 'true');
  await user.tab();
  expect(time).toHaveValue(value);
  expect(time).toHaveAttribute('aria-invalid', 'true');
  expect(output).toHaveTextContent(new RegExp(date + 'T$'));
  await user.clear(time);
  await user.keyboard('1159');
  expect(time).toHaveValue('11:59');
  expect(time).not.toHaveAttribute('aria-invalid', 'true');
});
