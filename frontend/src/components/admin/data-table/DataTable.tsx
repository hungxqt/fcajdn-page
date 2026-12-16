import {
  getCoreRowModel,
  useLegacyTable as useReactTable,
  type LegacyColumnDef as ColumnDef,
} from '@tanstack/react-table/legacy';
import { flexRender, type RowData, type RowSelectionState, type SortingState } from '@tanstack/react-table';
import { ArrowDown, ArrowUp, ArrowUpDown, ChevronLeft, ChevronRight } from 'lucide-react';
import { createContext, useContext, useEffect, useMemo, useState, type MouseEvent, type ReactNode } from 'react';
import { Button } from '@/components/ui/Button';
import { Checkbox } from '@/components/ui/Checkbox';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/shadcn/table';
import { cn } from '@/lib/utils';
import type { PageMeta } from '@/types/api';

interface SelectionCellContextValue {
  canSelect: (row: RowData) => boolean;
  getLabel: (row: RowData, index: number) => string;
  getGroup: (row: RowData) => string | undefined;
  toggle: (row: RowData, checked: boolean) => void;
  isSelected: (row: RowData) => boolean;
  showSelectAll: boolean;
  selectAllChecked?: boolean | 'indeterminate';
  selectAllLabel: string;
  onSelectAll?: (checked: boolean) => void;
}

const SelectionCellContext = createContext<SelectionCellContextValue>({
  canSelect: () => true,
  getLabel: (_row, index) => `Select row ${index + 1}`,
  getGroup: () => undefined,
  toggle: () => undefined,
  isSelected: () => false,
  showSelectAll: true,
  selectAllChecked: undefined,
  selectAllLabel: 'Select all rows on this page',
  onSelectAll: undefined,
});

function SelectionHeader({
  allSelected,
  someSelected,
  onToggleFallback,
}: {
  allSelected: boolean;
  someSelected: boolean;
  onToggleFallback: (next: boolean) => void;
}) {
  const context = useContext(SelectionCellContext);
  if (!context.showSelectAll) return null;
  const checked =
    context.selectAllChecked ?? (allSelected ? true : someSelected ? 'indeterminate' : false);
  return (
    <Checkbox
      className="ui-touch-target"
      aria-label={context.selectAllLabel}
      checked={checked}
      onCheckedChange={(next) =>
        context.onSelectAll ? context.onSelectAll(Boolean(next)) : onToggleFallback(Boolean(next))
      }
    />
  );
}

function SelectionCell({ row, index, tableAllowsSelection, onClick }: { row: RowData; index: number; tableAllowsSelection: boolean; onClick: (event: MouseEvent) => void }) {
  const context = useContext(SelectionCellContext);
  const handleChange = (next: boolean) => {
    context.toggle(row, next);
  };
  return <Checkbox className="ui-touch-target" data-selection-group={context.getGroup(row)} aria-label={context.getLabel(row, index)} checked={context.isSelected(row)} disabled={!tableAllowsSelection || !context.canSelect(row)} onClick={onClick} onCheckedChange={(next) => handleChange(Boolean(next))} />;
}

export interface DataTableProps<TData extends RowData> {
  ariaLabel: string;
  columns: ColumnDef<TData>[];
  data: TData[];
  getRowId: (row: TData) => string;
  meta?: PageMeta;
  onPageChange?: (page: number) => void;
  onRowOpen?: (row: TData) => void;
  selectedId?: string | null;
  enableSelection?: boolean;
  selection?: RowSelectionState;
  onSelectionChange?: (selection: RowSelectionState) => void;
  onRowSelectionToggle?: (row: TData, checked: boolean) => void;
  getSelectionLabel?: (row: TData) => string;
  canSelectRow?: (row: TData) => boolean;
  selectionGroupKey?: (row: TData) => string;
  selectAllChecked?: boolean | 'indeterminate';
  onSelectAll?: (checked: boolean) => void;
  selectAllLabel?: string;
  showSelectAll?: boolean;
  sorting?: SortingState;
  onSortingChange?: (sorting: SortingState) => void;
  mobileCard?: (row: TData, selected: boolean) => ReactNode;
  caption?: string;
  className?: string;
  fixedLayout?: boolean;
  /** Width classes per column id, applied to header cells when `fixedLayout` is set (CSP forbids inline styles). */
  columnWidthClassNames?: Record<string, string>;
  topPaginationLabel?: string;
}

export function DataTable<TData extends RowData>({
  ariaLabel,
  columns,
  data,
  getRowId,
  meta,
  onPageChange,
  onRowOpen,
  selectedId,
  enableSelection = false,
  selection,
  onSelectionChange,
  onRowSelectionToggle,
  getSelectionLabel,
  canSelectRow,
  selectionGroupKey,
  selectAllChecked,
  onSelectAll,
  selectAllLabel = 'Select all rows on this page',
  showSelectAll = true,
  sorting,
  onSortingChange,
  mobileCard,
  caption,
  className,
  fixedLayout,
  columnWidthClassNames,
  topPaginationLabel,
}: DataTableProps<TData>) {
  const [internalSelection, setInternalSelection] = useState<RowSelectionState>({});
  const [isMobile, setIsMobile] = useState(() => typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 1023px)').matches);
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return;
    const query = window.matchMedia('(max-width: 1023px)');
    const sync = () => setIsMobile(query.matches);
    query.addEventListener('change', sync);
    return () => query.removeEventListener('change', sync);
  }, []);
  const activeSelection = selection ?? internalSelection;
  const resolvedColumns = useMemo<ColumnDef<TData>[]>(() => {
    if (!enableSelection) return columns;
    return [
      {
        id: 'select',
        header: ({ table }) => (
          <SelectionHeader
            allSelected={table.getIsAllPageRowsSelected()}
            someSelected={table.getIsSomePageRowsSelected()}
            onToggleFallback={(next) => table.toggleAllPageRowsSelected(next)}
          />
        ),
        cell: ({ row }) => (
          <SelectionCell
            row={row.original}
            index={row.index}
            tableAllowsSelection={row.getCanSelect()}
            onClick={(event) => event.stopPropagation()}
          />
        ),
        enableSorting: false,
      },
      ...columns,
    ];
  }, [columns, enableSelection]);

  const table = useReactTable({
    data,
    columns: resolvedColumns,
    getCoreRowModel: getCoreRowModel(),
    getRowId,
    manualPagination: true,
    manualSorting: Boolean(onSortingChange),
    enableRowSelection: enableSelection ? (row) => canSelectRow?.(row.original) ?? true : false,
    state: { rowSelection: activeSelection, sorting: sorting ?? [] },
    onRowSelectionChange: (updater) => {
      const next = typeof updater === 'function' ? updater(activeSelection) : updater;
      if (onSelectionChange) onSelectionChange(next);
      else setInternalSelection(next);
    },
    onSortingChange: (updater) => {
      if (!onSortingChange) return;
      onSortingChange(typeof updater === 'function' ? updater(sorting ?? []) : updater);
    },
  });

  const selectedGroup = selectionGroupKey
    ? data.find((row) => activeSelection[getRowId(row)] && selectionGroupKey(row))
    : undefined;
  const selectedGroupValue = selectedGroup && selectionGroupKey ? selectionGroupKey(selectedGroup) : undefined;
  const selectionCellContext = useMemo<SelectionCellContextValue>(() => ({
    canSelect: (row) => {
      const typedRow = row as TData;
      const baseAllowed = canSelectRow?.(typedRow) ?? true;
      if (!baseAllowed || !selectionGroupKey || !selectedGroupValue) return baseAllowed;
      return Boolean(activeSelection[getRowId(typedRow)]) || selectionGroupKey(typedRow) === selectedGroupValue;
    },
    getLabel: (row, index) => getSelectionLabel?.(row as TData) ?? `Select row ${index + 1}`,
    getGroup: (row) => selectionGroupKey?.(row as TData),
    isSelected: (row) => Boolean(activeSelection[getRowId(row as TData)]),
    toggle: (row, checked) => {
      const id = getRowId(row as TData);
      const next: RowSelectionState = { ...activeSelection };
      if (checked) next[id] = true;
      else delete next[id];
      setInternalSelection(next);
      onSelectionChange?.(next);
      onRowSelectionToggle?.(row as TData, checked);
    },
    showSelectAll,
    selectAllChecked,
    selectAllLabel,
    onSelectAll,
  }), [activeSelection, canSelectRow, getRowId, getSelectionLabel, onRowSelectionToggle, onSelectAll, onSelectionChange, selectAllChecked, selectAllLabel, selectedGroupValue, selectionGroupKey, showSelectAll]);

  const pagination = (label: string) => meta && onPageChange ? (
    <nav className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3" aria-label={label}>
      <p className="ui-m-0 font-mono text-sm text-text-muted tabular-nums">
        Page {meta.page}/{Math.max(1, meta.total_pages)} · {meta.total_items} records
      </p>
      <div className="ui-flex ui-items-center ui-gap-2">
        <Button className="ui-touch-target" size="sm" variant="outline" disabled={meta.page <= 1} onClick={() => onPageChange(meta.page - 1)}>
          <ChevronLeft className="size-ext-16" aria-hidden="true" /> Previous
        </Button>
        <Button className="ui-touch-target" size="sm" variant="outline" disabled={meta.page >= meta.total_pages} onClick={() => onPageChange(meta.page + 1)}>
          Next <ChevronRight className="size-ext-16" aria-hidden="true" />
        </Button>
      </div>
    </nav>
  ) : null;

  return (
    <SelectionCellContext.Provider value={selectionCellContext}>
    <div className={cn('ui-flex ui-flex-col ui-gap-4', className)} data-slot="data-table">
      {topPaginationLabel && meta && meta.total_pages > 1 ? pagination(topPaginationLabel) : null}
      {mobileCard && isMobile ? (
        <div className="ui-flex ui-flex-col ui-gap-3" aria-label={ariaLabel}>
          {table.getRowModel().rows.map((row) => (
            <div key={row.id}>{mobileCard(row.original, selectedId === row.id)}</div>
          ))}
        </div>
      ) : null}

      {!mobileCard || !isMobile ? (
      <div className="rounded-md border border-solid border-border-hairline bg-surface-base">
        <Table aria-label={ariaLabel} className={fixedLayout ? 'table-fixed' : undefined}>
          {caption ? <caption className="sr-only">{caption}</caption> : null}
          <TableHeader>
            {table.getHeaderGroups().map((group) => (
              <TableRow key={group.id}>
                {group.headers.map((header) => {
                  const sortable = header.column.getCanSort();
                  const direction = header.column.getIsSorted();
                  const ariaSort = direction === 'asc' ? 'ascending' : direction === 'desc' ? 'descending' : 'none';
                  return (
                    <TableHead
                      key={header.id}
                      aria-sort={sortable ? ariaSort : undefined}
                      className={fixedLayout ? (header.column.id === 'select' ? 'w-12' : columnWidthClassNames?.[header.column.id]) : undefined}
                    >
                      {header.isPlaceholder ? null : sortable ? (
                        <button
                          type="button"
                          className="ui-flex min-h-control-lg ui-items-center ui-gap-2 rounded-sm border-0 bg-transparent px-2 font-sans text-sm font-medium text-text-strong outline-hidden hover:bg-surface-muted focus-visible:shadow-focus"
                          onClick={header.column.getToggleSortingHandler()}
                        >
                          {flexRender(header.column.columnDef.header, header.getContext())}
                          {direction === 'asc' ? <ArrowUp className="size-ext-16" aria-hidden="true" /> : direction === 'desc' ? <ArrowDown className="size-ext-16" aria-hidden="true" /> : <ArrowUpDown className="size-ext-16" aria-hidden="true" />}
                        </button>
                      ) : flexRender(header.column.columnDef.header, header.getContext())}
                    </TableHead>
                  );
                })}
              </TableRow>
            ))}
          </TableHeader>
          <TableBody>
            {table.getRowModel().rows.map((row) => (
              <TableRow
                key={row.id}
                data-state={selectedId === row.id ? 'selected' : undefined}
                className={onRowOpen ? 'cursor-pointer' : undefined}
                tabIndex={onRowOpen ? 0 : undefined}
                onClick={(event) => {
                  event.currentTarget.focus();
                  onRowOpen?.(row.original);
                }}
                onKeyDown={(event) => {
                  if (event.target === event.currentTarget && onRowOpen && (event.key === 'Enter' || event.key === ' ')) {
                    event.preventDefault();
                    onRowOpen(row.original);
                  }
                }}
              >
                {row.getVisibleCells().map((cell) => (
                  <TableCell key={cell.id}>{flexRender(cell.column.columnDef.cell, cell.getContext())}</TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      ) : null}

      {pagination('Pagination')}
    </div>
    </SelectionCellContext.Provider>
  );
}
