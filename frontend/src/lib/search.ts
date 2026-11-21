const POLISH_NORDIC_VIETNAMESE_MAP: Record<string, string> = {
  '\u0111': 'd',
  ł: 'l',
  ø: 'o',
};

/**
 * Fold Vietnamese and Latin diacritics to lowercase base characters, matching `public.f_vn_fold`
 * in PostgreSQL 17 across NFC and NFD inputs.
 */
export function replaceControlCharsWithSpace(value: string): string {
  let out = '';
  let inRun = false;
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      if (!inRun) {
        out += ' ';
        inRun = true;
      }
    } else {
      out += value[i];
      inRun = false;
    }
  }
  return out;
}

export function foldVietnameseSearch(raw: string): string {
  return replaceControlCharsWithSpace(raw)
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]+/g, '')
    .replace(/[\u0111łø]/g, (ch) => POLISH_NORDIC_VIETNAMESE_MAP[ch] ?? ch)
    .replace(/\s+/g, ' ')
    .trim();
}

/**
 * Returns `true` when the folded search string contains at least `min` Unicode code points,
 * preventing NFD single-character inputs (`"a\u0301"`) or combining-mark-only inputs from
 * firing premature `422 validation_failed` API requests.
 */
export function hasMinSearchTermLength(raw: string, min = 2): boolean {
  return Array.from(foldVietnameseSearch(raw)).length >= min;
}
