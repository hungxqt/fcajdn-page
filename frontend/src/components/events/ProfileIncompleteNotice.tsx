import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';

/** Warning shown when the API answers `profile_incomplete`; the user decides when to leave the page. */
export function ProfileIncompleteNotice({
  actionLabel = 'registering',
  missingItems,
  onUpdateProfile,
}: {
  actionLabel?: string;
  missingItems: string[];
  onUpdateProfile: () => void;
}) {
  return (
    <Alert
      tone="warning"
      title="Complete your applicant profile first"
      action={<Button type="button" onClick={onUpdateProfile}>Update application profile</Button>}
    >
      Add or fix the required information in your applicant profile before {actionLabel}.
      {missingItems.length > 0 ? (
        <>
          {' '}Fields to update
          <ul className="ui-m-0 ui-mt-2 list-disc pl-5">
            {missingItems.map((item) => <li key={item}>{item}</li>)}
          </ul>
        </>
      ) : null}
    </Alert>
  );
}
