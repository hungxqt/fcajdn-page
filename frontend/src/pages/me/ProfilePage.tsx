import { useState, type FormEvent } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { SelectField, TextInput } from '../../components/ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  EXPERIENCE_OPTIONS,
  OCCUPATION_OPTIONS,
  formValuesToPayload,
  profileToFormValues,
  sanitizeNextPath,
  validateProfileForm,
  type ProfileFormValues,
} from '../../lib/profile';
import type { UserView } from '../../types/api';

export function ProfilePage() {
  const { user } = useAuth();
  // The form state is seeded from the profile once, so mount it only after the user is loaded.
  return user ? <ProfileForm key={user.id} user={user} /> : null;
}

function ProfileForm({ user }: { user: UserView }) {
  const { setUserDirectly } = useAuth();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const next = sanitizeNextPath(searchParams.get('next'));
  const cameFromGate = searchParams.get('incomplete') === '1';

  const [values, setValues] = useState<ProfileFormValues>(() => profileToFormValues(user?.profile));
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);

  const set = <K extends keyof ProfileFormValues>(key: K, value: ProfileFormValues[K]) => {
    setSaved(false);
    setValues((prev) => ({ ...prev, [key]: value }));
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSaved(false);
    setFormError(null);
    const clientErrors = validateProfileForm(values);
    setErrors(clientErrors);
    if (Object.keys(clientErrors).length > 0) return;

    setSaving(true);
    try {
      const updated = await apiFetch<UserView>('/api/v1/me', {
        method: 'PATCH',
        body: formValuesToPayload(values),
      });
      setUserDirectly(updated);
      if (next) {
        navigate(next, { replace: true });
        return;
      }
      setSaved(true);
    } catch (err) {
      setErrors(extractFieldErrors(err));
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const student = values.occupation_status === 'student';
  const working = values.occupation_status === 'working';

  return (
    <div className="flex flex-col gap-5 profile-page">
      <div>
        <Link to="/me" className="text-sm text-subtle">
          ← Tài khoản &amp; Cài đặt
        </Link>
        <h1 className="page-title mt-2">Hồ sơ của tôi</h1>
        <p className="page-subtitle">
          Ban tổ chức dùng thông tin này để biết bạn là ai khi duyệt đơn đăng ký tham dự hoặc đề
          xuất diễn giả. Chỉ bạn và Ban tổ chức xem được.
        </p>
      </div>

      {cameFromGate ? (
        <Alert tone="warning" title="Cần hoàn thiện hồ sơ">
          Vui lòng điền đầy đủ hồ sơ trước khi đăng ký tham dự hoặc gửi đề xuất diễn giả.
          {next ? ' Sau khi lưu, bạn sẽ được đưa về trang trước đó.' : ''}
        </Alert>
      ) : null}

      <Card>
        <form onSubmit={handleSubmit} noValidate className="flex flex-col gap-4" aria-label="Hồ sơ">
          <SelectField
            id="profile-occupation"
            label="Bạn là"
            required
            value={values.occupation_status}
            error={errors.occupation_status}
            onChange={(e) => set('occupation_status', e.target.value as ProfileFormValues['occupation_status'])}
          >
            <option value="">Chọn...</option>
            {OCCUPATION_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </SelectField>

          {student ? (
            <TextInput
              id="profile-school"
              label="Trường đang theo học"
              required
              value={values.school_name}
              error={errors.school_name}
              onChange={(e) => set('school_name', e.target.value)}
            />
          ) : null}

          {working ? (
            <>
              <TextInput
                id="profile-job-title"
                label="Chức danh"
                required
                value={values.job_title}
                error={errors.job_title}
                onChange={(e) => set('job_title', e.target.value)}
              />
              <TextInput
                id="profile-company"
                label="Công ty (tùy chọn)"
                value={values.company_name}
                error={errors.company_name}
                onChange={(e) => set('company_name', e.target.value)}
              />
            </>
          ) : null}

          <SelectField
            id="profile-experience"
            label="Số năm kinh nghiệm cloud"
            required
            value={values.cloud_experience_band}
            error={errors.cloud_experience_band}
            onChange={(e) =>
              set('cloud_experience_band', e.target.value as ProfileFormValues['cloud_experience_band'])
            }
          >
            <option value="">Chọn...</option>
            {EXPERIENCE_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </SelectField>

          <TextInput
            id="profile-linkedin"
            label="Liên kết LinkedIn"
            required
            type="url"
            inputMode="url"
            placeholder="https://www.linkedin.com/in/..."
            hint="Bắt đầu bằng https://"
            value={values.linkedin_url}
            error={errors.linkedin_url}
            onChange={(e) => set('linkedin_url', e.target.value)}
          />
          <TextInput
            id="profile-facebook"
            label="Liên kết Facebook"
            required
            type="url"
            inputMode="url"
            placeholder="https://www.facebook.com/..."
            hint="Bắt đầu bằng https://"
            value={values.facebook_url}
            error={errors.facebook_url}
            onChange={(e) => set('facebook_url', e.target.value)}
          />

          {formError ? <Alert tone="destructive">{formError}</Alert> : null}
          {saved ? <Alert tone="success">Đã lưu hồ sơ.</Alert> : null}

          <div className="flex gap-2">
            <Button type="submit" disabled={saving}>
              {saving ? 'Đang lưu...' : 'Lưu hồ sơ'}
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}
