import { afterEach, describe, expect, it } from 'vitest';
import {
  clearAllRegistrationDrafts,
  clearRegistrationDraft,
  loadRegistrationDraft,
  saveRegistrationDraft,
} from '../registrationDraft';

afterEach(() => window.sessionStorage.clear());

describe('registration draft', () => {
  it('round-trips per user and event, ignores bad data and clears', () => {
    saveRegistrationDraft('user-a', 'ev-1', { reason: 'Learn Rust', answers: { q1: 'yes', q2: ['a', 'b'], q3: true } });
    expect(loadRegistrationDraft('user-a', 'ev-1')).toEqual({ reason: 'Learn Rust', answers: { q1: 'yes', q2: ['a', 'b'], q3: true } });
    expect(loadRegistrationDraft('user-a', 'ev-2')).toBeNull();
    window.sessionStorage.setItem('fcaj:registration-draft:user-a:ev-3', JSON.stringify({ reason: 1, answers: { q: { x: 1 } } }));
    expect(loadRegistrationDraft('user-a', 'ev-3')).toEqual({ reason: '', answers: {} });
    window.sessionStorage.setItem('fcaj:registration-draft:user-a:ev-4', '{not json');
    expect(loadRegistrationDraft('user-a', 'ev-4')).toBeNull();
    clearRegistrationDraft('user-a', 'ev-1');
    expect(loadRegistrationDraft('user-a', 'ev-1')).toBeNull();
    saveRegistrationDraft('user-a', 'ev-5', { reason: '  ', answers: {} });
    expect(window.sessionStorage.getItem('fcaj:registration-draft:user-a:ev-5')).toBeNull();
  });

  it('never shows one account the draft of another account on the same event', () => {
    saveRegistrationDraft('user-a', 'ev-1', { reason: 'A private reason', answers: { q1: 'A answer' } });
    expect(loadRegistrationDraft('user-b', 'ev-1')).toBeNull();
    // Reading as B also removes drafts that do not belong to B.
    expect(window.sessionStorage.getItem('fcaj:registration-draft:user-a:ev-1')).toBeNull();
  });

  it('ignores and removes legacy drafts that have no owner', () => {
    window.sessionStorage.setItem('fcaj:registration-draft:ev-1', JSON.stringify({ reason: 'Ownerless', answers: {} }));
    expect(loadRegistrationDraft('user-b', 'ev-1')).toBeNull();
    expect(window.sessionStorage.getItem('fcaj:registration-draft:ev-1')).toBeNull();
  });

  it('clearAllRegistrationDrafts removes every draft and nothing else', () => {
    saveRegistrationDraft('user-a', 'ev-1', { reason: 'One', answers: {} });
    saveRegistrationDraft('user-a', 'ev-2', { reason: 'Two', answers: {} });
    window.sessionStorage.setItem('other-key', 'kept');
    clearAllRegistrationDrafts();
    expect(window.sessionStorage.length).toBe(1);
    expect(window.sessionStorage.getItem('other-key')).toBe('kept');
  });
});
