import { Link } from 'react-router-dom';
import { Card } from '../components/ui/Card';
import { useDocumentTitle } from '../lib/useDocumentTitle';

export function NotFoundPage() {
  useDocumentTitle('Không tìm thấy trang');
  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          Không tìm thấy trang
        </h1>
        <p className="text-muted mt-2">
          Đường dẫn bạn truy cập không tồn tại hoặc đã được thay đổi trong phiên bản mới.
        </p>
        <div className="mt-6">
          <Link to="/events" className="btn btn-primary">
            Quay lại trang Sự kiện
          </Link>
        </div>
      </Card>
    </div>
  );
}
