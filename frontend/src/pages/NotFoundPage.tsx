import { Link } from 'react-router-dom';
import { Card } from '../components/ui/Card';
import { useI18n } from '../i18n/I18nContext';
import { useDocumentTitle } from '../lib/useDocumentTitle';

export function NotFoundPage() {
  const { t } = useI18n();
  useDocumentTitle(t('routes.notFound'));
  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title page-title-md">
          {t('notFound.title')}
        </h1>
        <p className="text-muted mt-2">
          {t('notFound.description')}
        </p>
        <div className="mt-6">
          <Link to="/events" className="btn btn-primary">
            {t('notFound.backToEvents')}
          </Link>
        </div>
      </Card>
    </div>
  );
}
