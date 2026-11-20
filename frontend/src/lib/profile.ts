import { ApiError } from './api';
import type {
  CloudExperienceBand,
  OccupationStatus,
  ProfileUpdatePayload,
  ProfileView,
} from '../types/api';

export const PROFILE_PATH = '/me/profile';
export const PROFILE_LINK_MAX = 512;
export const PROFILE_TEXT_MAX = 200;

export const OCCUPATION_OPTIONS: { value: OccupationStatus; label: string }[] = [
  { value: 'student', label: 'Sinh viên' },
  { value: 'working', label: 'Đi làm' },
];

export const EXPERIENCE_OPTIONS: { value: CloudExperienceBand; label: string }[] = [
  { value: 'lt_1', label: 'Dưới 1 năm' },
  { value: '1_3', label: '1 - 3 năm' },
  { value: '3_5', label: '3 - 5 năm' },
  { value: 'gt_5', label: 'Trên 5 năm' },
];

export interface ProfileFormValues {
  occupation_status: OccupationStatus | '';
  school_name: string;
  cloud_experience_band: CloudExperienceBand | '';
  job_title: string;
  company_name: string;
  linkedin_url: string;
  facebook_url: string;
}

export function profileToFormValues(profile: ProfileView | undefined): ProfileFormValues {
  return {
    occupation_status: profile?.occupation_status ?? '',
    school_name: profile?.school_name ?? '',
    cloud_experience_band: profile?.cloud_experience_band ?? '',
    job_title: profile?.job_title ?? '',
    company_name: profile?.company_name ?? '',
    linkedin_url: profile?.linkedin_url ?? '',
    facebook_url: profile?.facebook_url ?? '',
  };
}

function validateLink(value: string): string | null {
  const v = value.trim();
  if (!v) return 'Vui lòng nhập liên kết.';
  if (v.length > PROFILE_LINK_MAX) return `Liên kết tối đa ${PROFILE_LINK_MAX} ký tự.`;
  if (!/^https:\/\/[^\s/?#][^\s]*$/i.test(v)) return 'Liên kết phải bắt đầu bằng https://.';
  return null;
}

function validateText(value: string, required: boolean, requiredMessage: string): string | null {
  const v = value.trim();
  if (!v) return required ? requiredMessage : null;
  if (v.length > PROFILE_TEXT_MAX) return `Tối đa ${PROFILE_TEXT_MAX} ký tự.`;
  return null;
}

/** Mirrors `models::users::validate_profile`; the server stays the authority. */
export function validateProfileForm(values: ProfileFormValues): Record<string, string> {
  const errors: Record<string, string> = {};
  if (!values.occupation_status) errors.occupation_status = 'Vui lòng chọn trạng thái.';
  if (!values.cloud_experience_band) {
    errors.cloud_experience_band = 'Vui lòng chọn số năm kinh nghiệm cloud.';
  }
  const school = validateText(
    values.school_name,
    values.occupation_status === 'student',
    'Vui lòng nhập tên trường.',
  );
  if (school) errors.school_name = school;
  const job = validateText(
    values.job_title,
    values.occupation_status === 'working',
    'Vui lòng nhập chức danh.',
  );
  if (job) errors.job_title = job;
  const company = validateText(values.company_name, false, '');
  if (company) errors.company_name = company;
  const linkedin = validateLink(values.linkedin_url);
  if (linkedin) errors.linkedin_url = linkedin;
  const facebook = validateLink(values.facebook_url);
  if (facebook) errors.facebook_url = facebook;
  return errors;
}

/** Body of the PATCH: fields of the other occupation are cleared so stale data is not kept. */
export function formValuesToPayload(values: ProfileFormValues): ProfileUpdatePayload {
  const student = values.occupation_status === 'student';
  return {
    occupation_status: values.occupation_status || null,
    school_name: student ? values.school_name.trim() : '',
    cloud_experience_band: values.cloud_experience_band || null,
    job_title: student ? '' : values.job_title.trim(),
    company_name: student ? '' : values.company_name.trim(),
    linkedin_url: values.linkedin_url.trim(),
    facebook_url: values.facebook_url.trim(),
  };
}

export function isProfileIncompleteError(err: unknown): err is ApiError {
  return err instanceof ApiError && err.code === 'profile_incomplete';
}

/** Only same-origin absolute paths are accepted as a post-save destination. */
export function sanitizeNextPath(next: string | null | undefined): string | null {
  if (!next || !next.startsWith('/') || next.startsWith('//') || next.includes('\\')) return null;
  return next;
}

export function profileRedirectPath(next: string): string {
  return `${PROFILE_PATH}?incomplete=1&next=${encodeURIComponent(next)}`;
}
