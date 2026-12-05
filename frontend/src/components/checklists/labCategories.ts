import { BookOpen, Cloud, GitBranch, Terminal, Wifi, Wrench, type LucideIcon } from 'lucide-react';
import type { LabChecklistCategory } from '../../types/api';

export interface ChecklistCategoryOption {
  value: string;
  label: string;
}

export const LAB_CHECKLIST_CATEGORY_META: Record<
  LabChecklistCategory,
  { label: string; Icon: LucideIcon }
> = {
  aws_account: { label: 'AWS account', Icon: Cloud },
  cli_tools: { label: 'CLI & tools', Icon: Terminal },
  repository: { label: 'Repository', Icon: GitBranch },
  documentation: { label: 'Documentation', Icon: BookOpen },
  hardware_network: { label: 'Device & network', Icon: Wifi },
  other: { label: 'Other', Icon: Wrench },
};

export const LAB_CHECKLIST_CATEGORY_OPTIONS: ChecklistCategoryOption[] = (
  Object.keys(LAB_CHECKLIST_CATEGORY_META) as LabChecklistCategory[]
).map((value) => ({
  value,
  label: LAB_CHECKLIST_CATEGORY_META[value].label,
}));

export function getLabChecklistCategoryMeta(category: string): {
  label: string;
  Icon: LucideIcon;
} {
  if (category in LAB_CHECKLIST_CATEGORY_META) {
    return LAB_CHECKLIST_CATEGORY_META[category as LabChecklistCategory];
  }
  return LAB_CHECKLIST_CATEGORY_META.other;
}
