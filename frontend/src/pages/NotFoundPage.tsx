import { Link } from 'react-router-dom';
import { Card } from '../components/ui/Card';
import { useDocumentTitle } from '../lib/useDocumentTitle';

export function NotFoundPage() {
  useDocumentTitle('Page not found');
  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">Page not found</h1>
        <p className="text-muted mt-2">
          This address does not exist or has changed.
        </p>
        <div className="mt-6">
          <Link to="/events" className="btn btn-primary">
            Back to events
          </Link>
        </div>
      </Card>
    </div>
  );
}
