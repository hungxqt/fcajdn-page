import '@testing-library/jest-dom/vitest';
import type { RowSelectionState } from '@tanstack/react-table';
import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { StrictMode, useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { DataTable } from './DataTable';

interface Item { id: string; name: string }
const data: Item[] = [{ id: 'one', name: 'One' }];
const columns: ColumnDef<Item>[] = [{ accessorKey: 'name', header: 'Name' }];

describe('DataTable row keyboard actions', () => {
  it.each(['{Enter}', '[Space]'])('opens the row only when %s is pressed on the row', async (key) => {
    const user = userEvent.setup();
    const onRowOpen = vi.fn();
    const onReview = vi.fn();
    const actionColumn: ColumnDef<Item> = {
      id: 'action',
      header: 'Action',
      cell: () => (
        <button type="button" onClick={(event) => {
          event.stopPropagation();
          onReview();
        }}>
          Review
        </button>
      ),
    };
    render(
      <DataTable
        ariaLabel="Test table"
        columns={[...columns, actionColumn]}
        data={data}
        getRowId={(row) => row.id}
        onRowOpen={onRowOpen}
      />,
    );

    screen.getByRole('row', { name: 'One Review' }).focus();
    await user.keyboard(key);
    expect(onRowOpen).toHaveBeenCalledExactlyOnceWith(data[0]);

    const review = screen.getByRole('button', { name: 'Review' });
    review.focus();
    await user.keyboard(key);
    expect(onReview).toHaveBeenCalledTimes(1);
    expect(onRowOpen).toHaveBeenCalledTimes(1);
    expect(review).toHaveFocus();
  });
});

describe('DataTable selection in StrictMode', () => {
  it('selects once on first click and deselects once on second click', () => {
    const onToggle = vi.fn();
    function Harness() {
      const [selection, setSelection] = useState<RowSelectionState>({});
      return <DataTable ariaLabel="Test table" columns={columns} data={data} getRowId={(row) => row.id} enableSelection selection={selection} onSelectionChange={setSelection} onRowSelectionToggle={onToggle} getSelectionLabel={(row) => `Select ${row.name}`} />;
    }
    render(<StrictMode><Harness /></StrictMode>);
    const checkbox = screen.getByRole('checkbox', { name: 'Select One' });
    fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();
    expect(onToggle).toHaveBeenCalledTimes(1);
    expect(onToggle).toHaveBeenLastCalledWith(data[0], true);
    fireEvent.click(checkbox);
    expect(checkbox).not.toBeChecked();
    expect(onToggle).toHaveBeenCalledTimes(2);
    expect(onToggle).toHaveBeenLastCalledWith(data[0], false);
  });
});
