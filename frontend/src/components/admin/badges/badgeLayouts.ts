import type { BadgeLayout } from '@/types/api';

export const BADGE_LAYOUT_OPTIONS: Array<{
  value: BadgeLayout;
  label: string;
  cardsPerPage: number;
}> = [
  { value: 'a4_8up', label: 'A4 Sheet · 8-up (2×4)', cardsPerPage: 8 },
  { value: 'a4_4up', label: 'A4 Sheet · 4-up (2×2)', cardsPerPage: 4 },
  { value: 'letter_8up', label: 'US Letter · 8-up (2×4)', cardsPerPage: 8 },
  { value: 'letter_4up', label: 'US Letter · 4-up (2×2)', cardsPerPage: 4 },
  { value: 'thermal_100x62', label: 'Thermal Roll · 100×62 mm', cardsPerPage: 1 },
  { value: 'thermal_4x3', label: 'Thermal Roll · 4×3 in', cardsPerPage: 1 },
];

export function cardsPerPageForLayout(layout: BadgeLayout): number {
  const match = BADGE_LAYOUT_OPTIONS.find((opt) => opt.value === layout);
  return match ? match.cardsPerPage : 8;
}
