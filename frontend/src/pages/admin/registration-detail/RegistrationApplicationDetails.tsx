import { Card } from '../../../components/ui/Card';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function RegistrationApplicationDetails({ controller: c }: { controller: RegistrationDetailController }) {
  const { registration } = c;
  if (!registration) return null;
  return (
    <Card>
      <h2 className="card-subtitle">Reason for attending</h2>
      {registration.application?.reason ? (
        <p className="m-0 pre-wrap-break leading-relaxed">{registration.application.reason}</p>
      ) : (
        <p className="text-muted m-0">No attendance reason was provided.</p>
      )}
    </Card>
  );
}
