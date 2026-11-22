import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { WaitlistDialogs } from './waitlist/WaitlistDialogs';
import { WaitlistFilters } from './waitlist/WaitlistFilters';
import { WaitlistResults } from './waitlist/WaitlistResults';
import { useWaitlistPage } from './waitlist/useWaitlistPage';

/**
 * v1.7 / v1.10 Admin waiting list (API-66 list, API-67 promote, API-68 promote-next,
 * API-69 reject, API-86 single & multi-select targeted extra slots).
 * Promotion and targeted extra-slot allocation only move entries to "awaiting review";
 * attendance is NEVER confirmed until Admin approves via API-50.
 */
export function AdminWaitlistPage() {
  useDocumentTitle('Waitlist management');
  const controller = useWaitlistPage();
  return (
    <div className="flex flex-col gap-5">
      <WaitlistFilters controller={controller} />
      <WaitlistResults controller={controller} />
      <WaitlistDialogs controller={controller} />
    </div>
  );
}