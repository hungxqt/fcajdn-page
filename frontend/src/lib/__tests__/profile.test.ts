import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import {
  formValuesToPayload,
  isProfileIncompleteError,
  profileRedirectPath,
  profileToFormValues,
  sanitizeNextPath,
  validateProfileForm,
  type ProfileFormValues,
} from '../profile';

const complete: ProfileFormValues = {
  occupation_status: 'working',
  school_name: '',
  cloud_experience_band: '1_3',
  job_title: 'SRE',
  company_name: '',
  linkedin_url: 'https://www.linkedin.com/in/an',
  facebook_url: 'https://www.facebook.com/an',
};

describe('profile helpers', () => {
  it('accepts a complete working profile and a complete student profile', () => {
    expect(validateProfileForm(complete)).toEqual({});
    expect(
      validateProfileForm({
        ...complete,
        occupation_status: 'student',
        school_name: 'ĐH Bách Khoa',
        job_title: '',
      }),
    ).toEqual({});
  });

  it('reports every required field of an empty form', () => {
    expect(Object.keys(validateProfileForm(profileToFormValues(undefined))).sort()).toEqual([
      'cloud_experience_band',
      'facebook_url',
      'linkedin_url',
      'occupation_status',
    ]);
  });

  it('requires a school for students and a job title for working people', () => {
    expect(
      validateProfileForm({ ...complete, occupation_status: 'student' }).school_name,
    ).toBeDefined();
    expect(validateProfileForm({ ...complete, job_title: '  ' }).job_title).toBeDefined();
  });

  it('rejects links that are not https or too long', () => {
    expect(
      validateProfileForm({ ...complete, linkedin_url: 'http://x.test/a' }).linkedin_url,
    ).toMatch(/https/);
    expect(
      validateProfileForm({ ...complete, facebook_url: 'javascript:alert(1)' }).facebook_url,
    ).toBeDefined();
    expect(
      validateProfileForm({ ...complete, facebook_url: 'https://a b.test' }).facebook_url,
    ).toBeDefined();
    expect(
      validateProfileForm({ ...complete, facebook_url: `https://x.test/${'a'.repeat(520)}` })
        .facebook_url,
    ).toMatch(/512/);
  });

  it('clears the fields of the other occupation in the payload', () => {
    expect(
      formValuesToPayload({
        ...complete,
        occupation_status: 'student',
        school_name: ' ĐH ',
        job_title: 'old',
        company_name: 'old',
      }),
    ).toMatchObject({ school_name: 'ĐH', job_title: '', company_name: '' });
  });

  it('detects the profile_incomplete API error', () => {
    const err = new ApiError({ status: 409, code: 'profile_incomplete', description: 'x' });
    expect(isProfileIncompleteError(err)).toBe(true);
    expect(
      isProfileIncompleteError(new ApiError({ status: 409, code: 'event_full', description: 'x' })),
    ).toBe(false);
    expect(isProfileIncompleteError(new Error('x'))).toBe(false);
  });

  it('only accepts same-origin absolute paths as next destination', () => {
    expect(sanitizeNextPath('/events/ev-1')).toBe('/events/ev-1');
    expect(sanitizeNextPath('//evil.test')).toBeNull();
    expect(sanitizeNextPath('https://evil.test')).toBeNull();
    expect(sanitizeNextPath('/\\evil')).toBeNull();
    expect(sanitizeNextPath(null)).toBeNull();
    expect(profileRedirectPath('/events/ev-1')).toBe(
      '/me/profile?incomplete=1&next=%2Fevents%2Fev-1',
    );
  });
});
