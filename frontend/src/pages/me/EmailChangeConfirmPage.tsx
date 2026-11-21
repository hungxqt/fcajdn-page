import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { confirmEmailChange } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { saveSession } from '../../lib/storage';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';

export function EmailChangeConfirmPage() {
  const { user, setUserDirectly } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();

  // Capture query token once on mount, then strip it from URL so it does not leak via Referer/history.
  const [token] = useState<string>(() => searchParams.get('token')?.trim() ?? '');
  const [confirming, setConfirming] = useState(false);
  const [confirmedEmail, setConfirmedEmail] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (searchParams.has('token')) {
      const next = new URLSearchParams(searchParams);
      next.delete('token');
      setSearchParams(next, { replace: true });
    }
  }, [searchParams, setSearchParams]);

  const handleConfirm = async () => {
    if (!token || confirming) return;
    setConfirming(true);
    setErrorMsg(null);
    try {
      const res = await confirmEmailChange(token);
      saveSession(res.access_token, res.expires_in);
      setUserDirectly(res.user);
      setConfirmedEmail(res.user.email);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setConfirming(false);
    }
  };

  if (confirmedEmail) {
    return (
      <div className="auth-container">
        <Card>
          <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong">
            Đổi email thành công
          </h1>
          <Alert tone="success" className="ui-mt-4">
            Địa chỉ email tài khoản đã được cập nhật thành <strong>{confirmedEmail}</strong>. Phiên
            đăng nhập mới đã được kích hoạt và các phiên cũ đã bị thu hồi.
          </Alert>
          <div className="[margin-top:var(--spacing-5)] ui-flex ui-gap-3 ui-flex-wrap">
            <Button asChild>
              <Link to="/me">Quay lại trang tài khoản</Link>
            </Button>
          </div>
        </Card>
      </div>
    );
  }

  return (
    <div className="auth-container">
      <Card>
        <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong">
          Xác nhận đổi địa chỉ email
        </h1>

        {!token ? (
          <>
            <Alert tone="destructive" className="ui-mt-4">
              Liên kết xác nhận không hợp lệ hoặc thiếu mã xác thực. Vui lòng tạo lại yêu cầu trong
              trang tài khoản.
            </Alert>
            <div className="[margin-top:var(--spacing-5)]">
              <Button asChild variant="secondary">
                <Link to="/me">Quay lại trang tài khoản</Link>
              </Button>
            </div>
          </>
        ) : (
          <div className="ui-flex-col ui-gap-4 ui-mt-4">
            {user ? (
              <div className="text-sm text-muted">
                <div>
                  Tài khoản: <strong className="text-primary">{user.name}</strong> ({user.email})
                </div>
                {user.pending_email_change ? (
                  <div className="[margin-top:var(--spacing-1)]">
                    Email mới dự kiến:{' '}
                    <strong className="text-primary">
                      {user.pending_email_change.pending_email}
                    </strong>{' '}
                    • Hết hạn:{' '}
                    <span className="tabular-nums">
                      {formatEventDateTime(user.pending_email_change.expires_at)}
                    </span>
                  </div>
                ) : null}
              </div>
            ) : null}

            <p className="text-sm text-secondary m-0">
              Nhấn nút bên dưới để hoàn tất việc chuyển sang địa chỉ email mới. Sau khi xác nhận,
              bạn sẽ dùng địa chỉ email mới để đăng nhập và các phiên đăng nhập cũ sẽ được làm mới.
            </p>

            {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

            <div className="ui-flex ui-items-center ui-gap-3 ui-flex-wrap">
              <Button type="button" loading={confirming} onClick={() => void handleConfirm()}>
                Xác nhận đổi email
              </Button>
              <Button asChild variant="secondary">
                <Link to="/me">Quay lại trang tài khoản</Link>
              </Button>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}
