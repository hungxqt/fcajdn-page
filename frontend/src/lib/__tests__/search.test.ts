import { describe, expect, it } from 'vitest';
import { foldVietnameseSearch, hasMinSearchTermLength } from '../search';

describe('search (Vietnamese diacritic folding & minimum length guard)', () => {
  it('folds NFC and NFD Vietnamese strings identically including đ/Đ', () => {
    const nfc = 'Đà Nẵng — Hội thảo Điện toán Đám mây';
    const nfd = nfc.normalize('NFD');
    expect(foldVietnameseSearch(nfc)).toBe('da nang — hoi thao dien toan dam may');
    expect(foldVietnameseSearch(nfd)).toBe('da nang — hoi thao dien toan dam may');
  });

  it('folds unaccented ASCII identically to accented equivalents', () => {
    expect(foldVietnameseSearch('Nguyễn Văn Ánh')).toBe('nguyen van anh');
    expect(foldVietnameseSearch('  Nguyen   Van Anh  ')).toBe('nguyen van anh');
  });

  it('rejects 1-character NFD decomposed letters and combining-mark-only strings for min=2', () => {
    // 'a' + combining acute has UTF-16 length 2, but folds to 1 character ('a')
    expect('a\u0301'.length).toBe(2);
    expect(hasMinSearchTermLength('a\u0301')).toBe(false);
    expect(hasMinSearchTermLength('Đ')).toBe(false);
    expect(hasMinSearchTermLength('\u0301\u0309\u0323')).toBe(false);
    expect(hasMinSearchTermLength('   ')).toBe(false);
  });

  it('accepts inputs with at least 2 folded base characters', () => {
    expect(hasMinSearchTermLength('Đà')).toBe(true);
    expect(hasMinSearchTermLength('Đa\u0300')).toBe(true);
    expect(hasMinSearchTermLength('AI')).toBe(true);
    expect(hasMinSearchTermLength('  ư\u0301c  ')).toBe(true);
  });
});
