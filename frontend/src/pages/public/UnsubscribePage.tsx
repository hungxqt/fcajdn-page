import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { Card } from '../../components/ui/Card';
import { Alert } from '../../components/ui/Alert';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { UnsubscribeResponse } from '../../types/api';

export function UnsubscribePage() {
  useDocumentTitle('Hủy nhận email thông báo');
  const [searchParams] = useSearchParams();
  const token = searchParams.get('token')?.trim() ?? '';

  const [status, setStatus] = useState<'loading' | 'success' | 'error'>(
    token ? 'loading' : 'error',
  );
  const [result, setResult] = useState<UnsubscribeResponse | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(
    token ? null : 'Liên kết hủy đăng ký nhận email thiếu mã xác thực.',
  );

  useEffect(() => {
    if (!token) return;
    let active = true;
    apiFetch<UnsubscribeResponse>('/api/v1/notification-preferences/unsubscribe', {
      method: 'POST',
      body: { token },
      skipAuthRedirect: true,
    })
      .then((res) => {
        if (!active) return;
        setResult(res);
        setStatus('success');
      })
      .catch((err) => {
        if (!active) return;
        setErrorMsg(getFriendlyErrorMessage(err));
        setStatus('error');
      });

    return () => {
      active = false;
    };
  }, [token]);

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title" style={{ fontSize: 24 }}>
          Hủy nhận email thông báo
        </h1>

        {status === 'loading' ? (
          <Alert tone="info" className="mt-4">
            Đang xử lý yêu cầu hủy nhận thông báo...
          </Alert>
        ) : null}

        {status === 'success' ? (
          <Alert tone="success" className="mt-4">
            Bạn đã hủy nhận email cho loại thông báo <strong>{result?.type ?? 'event_published'}</strong>. Bạn vẫn có thể bật lại bất cứ lúc nào trong phần Cài đặt tài khoản.
          </Alert>
        ) : null}

        {status === 'error' && errorMsg ? (
          <Alert tone="destructive" className="mt-4">
            {errorMsg}
          </Alert>
        ) : null}

        <div className="flex items-center gap-2 mt-6">
          <Link to="/events" className="btn btn-primary">
            Xem sự kiện
          </Link>
          <Link to="/settings/notifications" className="btn btn-secondary">
            Quản lý cài đặt thông báo
          </Link>
        </div>
      </Card>
    </div>
  );
}
