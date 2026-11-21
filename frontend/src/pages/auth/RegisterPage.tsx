import { useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { TextInput } from '../../components/ui/FormFields';
import { Button } from '../../components/ui/Button';
import { Input } from '../../components/ui/Input';
import { Label } from '../../components/ui/Label';
import { Alert } from '../../components/ui/Alert';
import { useAuth } from '../../context/AuthContext';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { validateEmail, validateName, validatePassword } from '../../lib/validation';

export function RegisterPage() {
  const { register } = useAuth();

  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [subscribe, setSubscribe] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [registeredEmail, setRegisteredEmail] = useState<string | null>(null);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const localErrs: Record<string, string> = {};
    const nameErr = validateName(name);
    if (nameErr) localErrs.name = nameErr;
    const emailErr = validateEmail(email);
    if (emailErr) localErrs.email = emailErr;
    const pwErr = validatePassword(password);
    if (pwErr) localErrs.password = pwErr;

    setFieldErrors(localErrs);
    if (Object.keys(localErrs).length > 0) return;

    setSubmitting(true);
    try {
      await register({
        name,
        email,
        password,
        subscribe_event_announcements: subscribe,
      });
      setRegisteredEmail(email.trim());
    } catch (err) {
      setFieldErrors(extractFieldErrors(err));
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  if (registeredEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="page-title text-2xl!">
            Kiểm tra hộp thư của bạn
          </h1>
          <Alert tone="success" className="mt-4">
            Yêu cầu đăng ký cho <strong>{registeredEmail}</strong> đã được tiếp nhận. Vui lòng mở liên kết trong email xác nhận để kích hoạt tài khoản trước khi đăng nhập.
          </Alert>
          <div className="flex items-center gap-2 mt-6">
            <Link to="/login" className="btn btn-primary">
              Đi đến trang Đăng nhập
            </Link>
            <Link to="/verify-email" className="btn btn-secondary">
              Gửi lại email xác nhận
            </Link>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">
          Tạo tài khoản
        </h1>
        <p className="page-subtitle">
          Một tài khoản dùng để đăng ký tham dự hoặc gửi đề xuất diễn giả theo từng sự kiện.
        </p>

        <form className="form-stack mt-6" onSubmit={handleSubmit} noValidate>
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="reg-name"
            autoComplete="name"
            label="Họ và tên"
            required
            placeholder="Nguyễn Văn A"
            value={name}
            onChange={(e) => setName(e.target.value)}
            error={fieldErrors.name}
          />

          <TextInput
            id="reg-email"
            type="email"
            autoComplete="email"
            label="Email"
            required
            placeholder="ban@example.com"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            error={fieldErrors.email}
          />

          <TextInput
            id="reg-password"
            type="password"
            autoComplete="new-password"
            label="Mật khẩu"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={fieldErrors.password}
            hint="Tối thiểu 12 ký tự, tối đa 128 ký tự."
          />

          <div className="flex! items-center! gap-2!">
            <Input
              id="reg-subscribe"
              type="checkbox"
              className="size-7 min-w-7 shrink-0 p-0"
              checked={subscribe}
              onChange={(event) => setSubscribe(event.target.checked)}
            />
            <Label htmlFor="reg-subscribe">
              Nhận email thông báo khi có sự kiện mới được công bố
            </Label>
          </div>

          <Button type="submit" size="lg" loading={submitting} className="mt-2">
            Đăng ký tài khoản
          </Button>

          <div className="text-xs text-subtle">
            Đã có tài khoản?{' '}
            <Link to="/login" className="ui-flex min-h-control-lg ui-items-center text-primary font-medium underline md:min-h-7">
              Đăng nhập ngay
            </Link>
          </div>
        </form>
      </Card>
    </div>
  );
}
