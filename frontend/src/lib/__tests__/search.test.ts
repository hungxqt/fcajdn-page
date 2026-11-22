import { describe, expect, it } from 'vitest';
import { foldVietnameseSearch, hasMinSearchTermLength } from '../search';

describe('search (Vietnamese diacritic folding and minimum length guard)', () => {
  it('folds NFC and NFD Vietnamese strings identically, including barred D', () => {
    const nfc = '\u0110\u00e0 N\u1eb5ng — H\u1ed9i th\u1ea3o \u0110i\u1ec7n to\u00e1n \u0110\u00e1m m\u00e2y';
    const nfd = nfc.normalize('NFD');
    expect(foldVietnameseSearch(nfc)).toBe('da nang — hoi thao dien toan dam may');
    expect(foldVietnameseSearch(nfd)).toBe('da nang — hoi thao dien toan dam may');
  });

  it('folds unaccented ASCII identically to accented equivalents', () => {
    expect(foldVietnameseSearch('Nguy\u1ec5n V\u0103n \u00c1nh')).toBe('nguyen van anh');
    expect(foldVietnameseSearch('  Nguyen   Van Anh  ')).toBe('nguyen van anh');
  });

  it('rejects one-character decomposed letters and combining-mark-only strings', () => {
    expect('a\u0301'.length).toBe(2);
    expect(hasMinSearchTermLength('a\u0301')).toBe(false);
    expect(hasMinSearchTermLength('\u0110')).toBe(false);
    expect(hasMinSearchTermLength('\u0301\u0309\u0323')).toBe(false);
    expect(hasMinSearchTermLength('   ')).toBe(false);
  });

  it('accepts inputs with at least two folded base characters', () => {
    expect(hasMinSearchTermLength('\u0110\u00e0')).toBe(true);
    expect(hasMinSearchTermLength('\u0110a\u0300')).toBe(true);
    expect(hasMinSearchTermLength('AI')).toBe(true);
    expect(hasMinSearchTermLength('  \u01b0\u0301c  ')).toBe(true);
  });
});
