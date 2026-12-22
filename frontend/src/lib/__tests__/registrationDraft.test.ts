import { afterEach, describe, expect, it } from 'vitest';
import {
  clearAllRegistrationDrafts,
  clearRegistrationDraft,
  clearRegistrationDraftsForUser,
  loadRegistrationDraft,
  pruneRegistrationDrafts,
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

  it('never shows one account the draft of another account on the same event (MA-T4-06)', () => {
    saveRegistrationDraft('user-a', 'ev-1', { reason: 'A private reason', answers: { q1: 'A answer' } });
    expect(loadRegistrationDraft('user-b', 'ev-1')).toBeNull();
    // Superseded behavior (PLAN.md D11): reading as B no longer deletes A's draft, so a switch
    // back to A finds it again (ADR-multi-account 3.9.6).
    expect(loadRegistrationDraft('user-a', 'ev-1')).toEqual({ reason: 'A private reason', answers: { q1: 'A answer' } });
  });

  it('never loads legacy drafts that have no owner, and pruning removes them', () => {
    window.sessionStorage.setItem('fcaj:registration-draft:ev-1', JSON.stringify({ reason: 'Ownerless', answers: {} }));
    expect(loadRegistrationDraft('user-b', 'ev-1')).toBeNull();
    pruneRegistrationDrafts(['user-b']);
    expect(window.sessionStorage.getItem('fcaj:registration-draft:ev-1')).toBeNull();
  });

  it('pruneRegistrationDrafts keeps the drafts of signed-in users only (MA-T4-06)', () => {
    saveRegistrationDraft('user-a', 'ev-1', { reason: 'A', answers: {} });
    saveRegistrationDraft('user-b', 'ev-1', { reason: 'B', answers: {} });
    saveRegistrationDraft('user-c', 'ev-2', { reason: 'C', answers: {} });
    window.sessionStorage.setItem('other-key', 'kept');

    pruneRegistrationDrafts(['user-a', 'user-b']);
    expect(loadRegistrationDraft('user-a', 'ev-1')?.reason).toBe('A');
    expect(loadRegistrationDraft('user-b', 'ev-1')?.reason).toBe('B');
    expect(loadRegistrationDraft('user-c', 'ev-2')).toBeNull();

    pruneRegistrationDrafts([]);
    expect(loadRegistrationDraft('user-a', 'ev-1')).toBeNull();
    expect(loadRegistrationDraft('user-b', 'ev-1')).toBeNull();
    expect(window.sessionStorage.getItem('other-key')).toBe('kept');
  });

  it('clearRegistrationDraftsForUser removes one user only, including ids that need encoding', () => {
    saveRegistrationDraft('user:a', 'ev-1', { reason: 'A1', answers: {} });
    saveRegistrationDraft('user:a', 'ev-2', { reason: 'A2', answers: {} });
    saveRegistrationDraft('user', 'ev-1', { reason: 'Other', answers: {} });

    clearRegistrationDraftsForUser('user:a');
    expect(loadRegistrationDraft('user:a', 'ev-1')).toBeNull();
    expect(loadRegistrationDraft('user:a', 'ev-2')).toBeNull();
    expect(loadRegistrationDraft('user', 'ev-1')?.reason).toBe('Other');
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
