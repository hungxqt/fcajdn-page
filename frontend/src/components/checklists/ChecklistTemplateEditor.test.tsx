import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { ChecklistTemplateEditor } from './ChecklistTemplateEditor';
import {
  validateChecklistDrafts,
  type ChecklistEditorItemDraft,
} from './checklistDraftUtils';

function customInlineStyledElements(container: HTMLElement): Element[] {
  return Array.from(container.querySelectorAll('[style]')).filter(
    (el) =>
      !(el.tagName === 'INPUT' && el.getAttribute('aria-hidden') === 'true') &&
      !el.closest('[data-slot="checkbox"]'),
  );
}

afterEach(() => {
  cleanup();
});

function makeItem(id: string, title: string, over: Partial<ChecklistEditorItemDraft> = {}): ChecklistEditorItemDraft {
  return {
    key: id,
    id: null,
    title,
    description: '',
    category: 'cli_tools',
    resource_url: '',
    resource_label: '',
    estimated_minutes: '10',
    is_required: true,
    ...over,
  };
}

describe('ChecklistTemplateEditor', () => {
  it('adds, reorders up/down, and removes checklist items with zero inline styles', () => {
    const onChange = vi.fn();
    const initial = [makeItem('k1', 'Install AWS CLI'), makeItem('k2', 'Clone workshop repo')];

    const { container, rerender } = render(
      <ChecklistTemplateEditor items={initial} onChange={onChange} />,
    );

    expect(customInlineStyledElements(container)).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: 'Move step 2 up' }));
    expect(onChange).toHaveBeenCalledTimes(1);
    const reordered = onChange.mock.calls[0][0] as ChecklistEditorItemDraft[];
    expect(reordered.map((x) => x.title)).toEqual(['Clone workshop repo', 'Install AWS CLI']);

    onChange.mockClear();
    fireEvent.click(screen.getByRole('button', { name: /Add step/i }));
    expect(onChange).toHaveBeenCalledTimes(1);
    const added = onChange.mock.calls[0][0] as ChecklistEditorItemDraft[];
    expect(added).toHaveLength(3);

    rerender(<ChecklistTemplateEditor items={added} onChange={onChange} />);
    onChange.mockClear();
    fireEvent.click(screen.getByRole('button', { name: 'Remove step 2' }));
    expect(onChange).toHaveBeenCalledTimes(1);
    const afterRemove = onChange.mock.calls[0][0] as ChecklistEditorItemDraft[];
    expect(afterRemove).toHaveLength(2);
    expect(afterRemove[0].title).toBe('Install AWS CLI');
  });

  it('rejects insecure URLs, short titles, and out-of-range minutes', () => {
    const errors = validateChecklistDrafts([
      makeItem('k1', 'Hi', {
        resource_url: 'http://insecure.example.com',
        estimated_minutes: '300',
      }),
    ]);

    expect(errors['items.0.title']).toMatch(/between 3 and 160/i);
    expect(errors['items.0.resource_url']).toMatch(/https:\/\//i);
    expect(errors['items.0.estimated_minutes']).toMatch(/between 1 and 240/i);
  });
});
