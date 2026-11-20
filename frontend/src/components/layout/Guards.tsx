import { useEffect, useState, type ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { getMyEmailOwnershipPolicy } from '../../lib/api';
import { LoadingState } from '../ui/Feedback';
import { Card } from '../ui/Card';
import { Alert } from '../ui/Alert';

export function RequireAuth({ children }: { children: ReactNode }) {
  const { user, loading, suspendedReason } = useAuth();
  const location = useLocation();

  if (loading) {
    return <LoadingState label="Đang kiểm tra phiên đăng nhập..." />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  return <>{children}</>;
}

export function RequireAdmin({ children }: { children: ReactNode }) {
  const { user, loading, isAdmin, suspendedReason, adminMfaEnrollmentRequired } = useAuth();
  const location = useLocation();
  const [mfaPolicyUserId, setMfaPolicyUserId] = useState<string | null>(null);

  const needsEnrollmentCheck = Boolean(!loading && user && isAdmin && !user.mfa_enabled);
  const policyRequiresAdminMfa = Boolean(user && mfaPolicyUserId === user.id);

  useEffect(() => {
    if (!needsEnrollmentCheck || !user) {
      return;
    }
    let active = true;
    const controller = new AbortController();
    getMyEmailOwnershipPolicy(controller.signal)
      .then((policy) => {
        if (active && policy.require_mfa_for_admins) {
          setMfaPolicyUserId(user.id);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      controller.abort();
    };
  }, [needsEnrollmentCheck, user]);

  if (loading) {
    return <LoadingState label="Đang kiểm tra quyền truy cập..." />;
  }

  if (suspendedReason) {
    return <Navigate to="/account-suspended" replace />;
  }

  if (!user) {
    const redirect = `${location.pathname}${location.search}`;
    return <Navigate to="/login" state={{ from: redirect }} replace />;
  }

  if (!isAdmin) {
    return (
      <Card>
        <Alert tone="destructive" title="Không có quyền truy cập">
          Trang quản trị chỉ dành cho tài khoản Quản trị viên (Admin).
        </Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            Quay lại trang Sự kiện
          </Link>
        </div>
      </Card>
    );
  }

  if (!user.mfa_enabled && (adminMfaEnrollmentRequired || policyRequiresAdminMfa)) {
    return (
      <Card>
        <Alert tone="warning" title="Bắt buộc bật xác thực hai yếu tố (2FA)">
          Hệ thống đang áp dụng chính sách bắt buộc Quản trị viên kích hoạt xác thực hai yếu tố
          (2FA) trước khi truy cập các trang quản trị. Vui lòng thiết lập ứng dụng xác thực trong
          phần cài đặt tài khoản cá nhân.
        </Alert>
        <div className="mt-4">
          <Link to="/me#mfa-security" className="btn btn-primary">
            Thiết lập 2FA ngay
          </Link>
        </div>
      </Card>
    );
  }

  return <>{children}</>;
}

export function GuestOnly({ children }: { children: ReactNode }) {
  const { user, loading } = useAuth();

  if (loading) {
    return <LoadingState label="Đang tải..." />;
  }

  if (user) {
    return <Navigate to="/events" replace />;
  }

  return <>{children}</>;
}
