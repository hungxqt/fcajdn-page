import '@testing-library/jest-dom/vitest';
import type { RowSelectionState } from '@tanstack/react-table';
import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import { fireEvent, render, screen } from '@testing-library/react';
import { StrictMode, useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { DataTable } from './DataTable';

interface Item { id: string; name: string }
const data: Item[] = [{ id: 'one', name: 'One' }];
const columns: ColumnDef<Item>[] = [{ accessorKey: 'name', header: 'Name' }];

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
