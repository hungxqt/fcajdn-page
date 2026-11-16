import { useEffect, useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { AvatarEditor } from '../../components/account/AvatarEditor';
import { EmailOwnershipSection } from '../../components/account/EmailOwnershipSection';
import { Badge, Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { LoadingState } from '../../components/ui/Feedback';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { saveSession } from '../../lib/storage';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { validateName, validatePassword } from '../../lib/validation';
import type {
  LoginResponse,
  NotificationPreferenceListResponse,
  NotificationPreferenceView,
  UserView,
} from '../../types/api';

export function AccountPage() {
  const { user, setUserDirectly, logoutAll } = useAuth();
  const navigate = useNavigate();

  const [name, setName] = useState(() => user?.name ?? '');
  const [nameSaving, setNameSaving] = useState(false);
  const [nameMsg, setNameMsg] = useState<string | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);

  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [pwSaving, setPwSaving] = useState(false);
  const [pwMsg, setPwMsg] = useState<string | null>(null);
  const [pwError, setPwError] = useState<string | null>(null);
  const [pwFieldErrors, setPwFieldErrors] = useState<Record<string, string>>({});

  const [prefs, setPrefs] = useState<NotificationPreferenceView[]>([]);
  const [prefsLoading, setPrefsLoading] = useState(true);
  const [prefsSaving, setPrefsSaving] = useState(false);
  const [prefsMsg, setPrefsMsg] = useState<string | null>(null);
  const [prefsError, setPrefsError] = useState<string | null>(null);

  const [logoutAllOpen, setLogoutAllOpen] = useState(false);
  const [loggingOutAll, setLoggingOutAll] = useState(false);

  useEffect(() => {
    let active = true;
    apiFetch<NotificationPreferenceListResponse>('/api/v1/me/notification-preferences')
      .then((res) => {
        if (active) setPrefs(res.data);
      })
      .catch((err) => {
        if (active) setPrefsError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (active) setPrefsLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const handleSaveName = async (e: FormEvent) => {
    e.preventDefault();
    setNameMsg(null);
    const err = validateName(name);
    if (err) {
      setNameError(err);
      return;
    }
    setNameError(null);
    setNameSaving(true);
    try {
      const updated = await apiFetch<UserView>('/api/v1/me', {
        method: 'PATCH',
        body: { name: name.trim() },
      });
      setUserDirectly(updated);
      setNameMsg('Đã cập nhật tên hiển thị.');
    } catch (apiErr) {
      setNameError(getFriendlyErrorMessage(apiErr));
    } finally {
      setNameSaving(false);
    }
  };

  const handleChangePassword = async (e: FormEvent) => {
    e.preventDefault();
    setPwMsg(null);
    setPwError(null);
    const errs: Record<string, string> = {};
    if (!currentPassword) errs.current_password = 'Vui lòng nhập mật khẩu hiện tại.';
    const newPwErr = validatePassword(newPassword);
    if (newPwErr) errs.new_password = newPwErr;
    setPwFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setPwSaving(true);
    try {
      const res = await apiFetch<LoginResponse>('/api/v1/me/password', {
        method: 'POST',
        body: { current_password: currentPassword, new_password: newPassword },
      });
      saveSession(res.access_token, res.expires_in);
      setUserDirectly(res.user);
      setCurrentPassword('');
      setNewPassword('');
      setPwMsg('Đổi mật khẩu thành công. Các phiên đăng nhập cũ đã bị thu hồi.');
    } catch (apiErr) {
      setPwFieldErrors(extractFieldErrors(apiErr));
      setPwError(getFriendlyErrorMessage(apiErr));
    } finally {
      setPwSaving(false);
    }
  };

  const handleTogglePreference = async (type: string, nextEnabled: boolean) => {
    setPrefsMsg(null);
    setPrefsError(null);
    setPrefsSaving(true);
    try {
      const res = await apiFetch<NotificationPreferenceListResponse>(
        '/api/v1/me/notification-preferences',
        {
          method: 'PUT',
          body: { preferences: [{ type, email_enabled: nextEnabled }] },
        },
      );
      setPrefs(res.data);
      setPrefsMsg('Đã lưu tùy chọn thông báo email.');
    } catch (err) {
      setPrefsError(getFriendlyErrorMessage(err));
    } finally {
      setPrefsSaving(false);
    }
  };

  const handleLogoutAll = async () => {
    setLoggingOutAll(true);
    await logoutAll();
    navigate('/login');
  };

  if (!user) return null;

  const isAccountVerified =
    user.verification?.status === 'verified' || user.email_verified;
  const verificationMethodLabel =
    user.verification?.method === 'admin_manual'
      ? 'Admin xác minh'
      : user.verification?.method === 'email_link'
        ? 'Liên kết email'
        : null;
  const isOwnershipProven = user.email_ownership?.status === 'proven';

  return (
    <div className="flex flex-col gap-6" style={{ maxWidth: 820 }}>
      <div className="page-header" style={{ marginBottom: 0 }}>
        <div>
          <h1 className="page-title">Tài khoản &amp; Cài đặt</h1>
          <p className="page-subtitle">Quản lý hồ sơ cá nhân, bảo mật và thông báo qua email.</p>
        </div>
      </div>

      <Card>
        <div className="flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-3">
            <UserAvatar
              avatar={user.avatar ?? null}
              name={user.name}
              userId={user.id}
              size={40}
              decorative
            />
            <div>
              <div className="font-semibold" style={{ fontSize: 16 }}>
                {user.name}
              </div>
              <div className="text-sm text-muted mt-1">{user.email}</div>
            </div>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <Badge tone={user.role === 'admin' ? 'ink' : 'neutral'}>
              {user.role === 'admin' ? 'Quản trị viên' : 'Thành viên'}
            </Badge>
            <Badge tone={isAccountVerified ? 'outline' : 'neutral'}>
              {isAccountVerified
                ? verificationMethodLabel
                  ? `Tài khoản đã xác minh (${verificationMethodLabel})`
                  : 'Tài khoản đã xác minh'
                : 'Chưa xác minh tài khoản'}
            </Badge>
            <Badge tone={isOwnershipProven ? 'ink' : 'neutral'}>
              {isOwnershipProven ? 'Đã chứng minh hộp thư' : 'Chưa chứng minh hộp thư'}
            </Badge>
          </div>
        </div>
        <div className="text-xs text-subtle mt-3">
          Ngày tham gia: {formatEventDateTime(user.created_at)}
        </div>
      </Card>

      <AvatarEditor />

      <EmailOwnershipSection />

      <Card>
        <h2 className="section-title">Cập nhật tên hiển thị</h2>
        <form className="form-stack" onSubmit={handleSaveName} noValidate>
          {nameMsg ? <Alert tone="success">{nameMsg}</Alert> : null}
          <TextInput
            id="profile-name"
            label="Họ và tên"
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={nameError ?? undefined}
          />
          <div className="flex justify-end">
            <Button type="submit" loading={nameSaving}>
              Lưu thay đổi
            </Button>
          </div>
        </form>
      </Card>

      <Card id="notifications">
        <h2 className="section-title">Tùy chọn thông báo email</h2>
        {prefsError ? (
          <Alert tone="destructive" className="mb-4">
            {prefsError}
          </Alert>
        ) : null}
        {prefsMsg ? (
          <Alert tone="success" className="mb-4">
            {prefsMsg}
          </Alert>
        ) : null}
        {prefsLoading ? (
          <LoadingState label="Đang tải cài đặt thông báo..." />
        ) : prefs.length === 0 ? (
          <p className="text-sm text-subtle" style={{ margin: 0 }}>
            Không có tùy chọn thông báo khả dụng.
          </p>
        ) : (
          <div className="flex flex-col gap-3">
            {prefs.map((pref) => (
              <div
                key={pref.type}
                className="card card-compact flex items-center justify-between gap-3 flex-wrap"
              >
                <div>
                  <div className="font-medium">
                    {pref.type === 'event_published'
                      ? 'Thông báo sự kiện mới được công bố'
                      : pref.type}
                  </div>
                  <div className="text-xs text-subtle mt-1">
                    {pref.email_enabled
                      ? 'Đang bật — nhận email khi có sự kiện mới.'
                      : 'Đang tắt — không gửi email quảng bá sự kiện mới.'}
                  </div>
                </div>
                <Button
                  variant={pref.email_enabled ? 'outline' : 'primary'}
                  size="sm"
                  disabled={prefsSaving}
                  onClick={() => handleTogglePreference(pref.type, !pref.email_enabled)}
                >
                  {pref.email_enabled ? 'Tắt thông báo' : 'Bật thông báo'}
                </Button>
              </div>
            ))}
          </div>
        )}
      </Card>

      <Card>
        <h2 className="section-title">Đổi mật khẩu</h2>
        <form className="form-stack" onSubmit={handleChangePassword} noValidate>
          {pwMsg ? <Alert tone="success">{pwMsg}</Alert> : null}
          {pwError ? <Alert tone="destructive">{pwError}</Alert> : null}

          <TextInput
            id="current-password"
            type="password"
            autoComplete="current-password"
            label="Mật khẩu hiện tại"
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={pwFieldErrors.current_password}
          />

          <TextInput
            id="new-password"
            type="password"
            autoComplete="new-password"
            label="Mật khẩu mới"
            required
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            error={pwFieldErrors.new_password}
            hint="Tối thiểu 12 ký tự."
          />

          <div className="flex justify-end">
            <Button type="submit" loading={pwSaving}>
              Cập nhật mật khẩu
            </Button>
          </div>
        </form>
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div>
            <h2 className="section-title" style={{ marginBottom: 4 }}>
              Phiên đăng nhập &amp; Bảo mật
            </h2>
            <p className="text-sm text-muted" style={{ margin: 0 }}>
              Thu hồi toàn bộ mã truy cập đang hoạt động trên tất cả thiết bị khác.
            </p>
          </div>
          <Button variant="destructive-outline" onClick={() => setLogoutAllOpen(true)}>
            Đăng xuất tất cả thiết bị
          </Button>
        </div>
      </Card>

      <Modal
        open={logoutAllOpen}
        title="Đăng xuất khỏi mọi thiết bị"
        onClose={() => !loggingOutAll && setLogoutAllOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setLogoutAllOpen(false)}
              disabled={loggingOutAll}
            >
              Hủy
            </Button>
            <Button variant="destructive" loading={loggingOutAll} onClick={handleLogoutAll}>
              Xác nhận đăng xuất
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Tất cả token đăng nhập hiện tại sẽ bị vô hiệu hóa ngay lập tức và bạn cần đăng nhập lại.
        </p>
      </Modal>
    </div>
  );
}
