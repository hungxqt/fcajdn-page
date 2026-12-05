import { countChars } from '../../lib/validation';
import type { LabChecklistCategory, LabChecklistItemInput } from '../../types/api';

export const CHECKLIST_MAX_ITEMS = 30;
export const CHECKLIST_TITLE_MIN_CHARS = 3;
export const CHECKLIST_TITLE_MAX_CHARS = 160;
export const CHECKLIST_DESCRIPTION_MAX_CHARS = 1000;
export const CHECKLIST_RESOURCE_URL_MAX_CHARS = 500;
export const CHECKLIST_RESOURCE_LABEL_MAX_CHARS = 80;
export const CHECKLIST_MINUTES_MIN = 1;
export const CHECKLIST_MINUTES_MAX = 240;

export interface ChecklistEditorItemDraft {
  key: string;
  id: string | null;
  title: string;
  description: string;
  category: string;
  resource_url: string;
  resource_label: string;
  estimated_minutes: string;
  is_required: boolean;
}

export function createEmptyChecklistDraft(
  key: string,
  defaultCategory = 'cli_tools',
): ChecklistEditorItemDraft {
  return {
    key,
    id: null,
    title: '',
    description: '',
    category: defaultCategory,
    resource_url: '',
    resource_label: '',
    estimated_minutes: '',
    is_required: true,
  };
}

export function toLabChecklistItemInput(draft: ChecklistEditorItemDraft): LabChecklistItemInput {
  const trimmedMins = draft.estimated_minutes.trim();
  const parsedMins = trimmedMins ? Number.parseInt(trimmedMins, 10) : NaN;
  const trimmedUrl = draft.resource_url.trim();
  const trimmedLabel = draft.resource_label.trim();
  const trimmedDesc = draft.description.trim();

  return {
    id: draft.id,
    title: draft.title.trim(),
    description: trimmedDesc ? trimmedDesc : null,
    category: (draft.category || 'other') as LabChecklistCategory,
    resource_url: trimmedUrl ? trimmedUrl : null,
    resource_label: trimmedLabel ? trimmedLabel : null,
    estimated_minutes: Number.isFinite(parsedMins) ? parsedMins : null,
    is_required: draft.is_required,
  };
}

export function validateChecklistDrafts(
  items: ChecklistEditorItemDraft[],
  options: { requireNonEmpty?: boolean; maxItems?: number } = {},
): Record<string, string> {
  const errors: Record<string, string> = {};
  const maxItems = options.maxItems ?? CHECKLIST_MAX_ITEMS;

  if (options.requireNonEmpty && items.length === 0) {
    errors.items = 'Add at least one checklist item.';
  }
  if (items.length > maxItems) {
    errors.items = `At most ${maxItems} active items are allowed.`;
  }

  items.forEach((item, idx) => {
    const title = item.title.trim();
    const titleLen = countChars(title);
    if (titleLen < CHECKLIST_TITLE_MIN_CHARS || titleLen > CHECKLIST_TITLE_MAX_CHARS) {
      errors[`items.${idx}.title`] =
        `Title must be between ${CHECKLIST_TITLE_MIN_CHARS} and ${CHECKLIST_TITLE_MAX_CHARS} characters.`;
    }
    const desc = item.description.trim();
    if (desc && countChars(desc) > CHECKLIST_DESCRIPTION_MAX_CHARS) {
      errors[`items.${idx}.description`] =
        `Instructions must not exceed ${CHECKLIST_DESCRIPTION_MAX_CHARS} characters.`;
    }
    const url = item.resource_url.trim();
    if (url) {
      if (countChars(url) > CHECKLIST_RESOURCE_URL_MAX_CHARS) {
        errors[`items.${idx}.resource_url`] =
          `Link URL must not exceed ${CHECKLIST_RESOURCE_URL_MAX_CHARS} characters.`;
      } else {
        try {
          const parsed = new URL(url);
          if (parsed.protocol !== 'https:' || /\s/.test(url)) {
            errors[`items.${idx}.resource_url`] = 'Resource links must use https:// with no spaces.';
          }
        } catch {
          errors[`items.${idx}.resource_url`] = 'Enter a valid https:// URL.';
        }
      }
    }
    const label = item.resource_label.trim();
    if (label && countChars(label) > CHECKLIST_RESOURCE_LABEL_MAX_CHARS) {
      errors[`items.${idx}.resource_label`] =
        `Link label must not exceed ${CHECKLIST_RESOURCE_LABEL_MAX_CHARS} characters.`;
    }
    const minsRaw = item.estimated_minutes.trim();
    if (minsRaw) {
      const mins = Number(minsRaw);
      if (!Number.isInteger(mins) || mins < CHECKLIST_MINUTES_MIN || mins > CHECKLIST_MINUTES_MAX) {
        errors[`items.${idx}.estimated_minutes`] =
          `Estimated time must be between ${CHECKLIST_MINUTES_MIN} and ${CHECKLIST_MINUTES_MAX} minutes.`;
      }
    }
  });

  return errors;
}
