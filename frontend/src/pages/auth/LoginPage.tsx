import { Card } from '../../components/ui/Card';
import { LoginForm } from '../../components/auth/LoginForm';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

export function LoginPage() {
  useDocumentTitle('Sign in');

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Sign in</h1>
        <p className="page-subtitle">Access your FCAJ Da Nang account.</p>
        <LoginForm mode="login" />
      </Card>
    </div>
  );
}
