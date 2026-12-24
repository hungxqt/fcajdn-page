import { useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { Alert } from './Alert';
import { Button } from './Button';

export function RemoteUpdateNotice({
  visible,
  message = 'This data was updated elsewhere while you were editing. Your unsaved edits were preserved.',
  onSyncLatest,
  onDismiss,
  className,
  actionLabel = 'Sync latest',
}: {
  visible: boolean;
  message?: string;
  onSyncLatest: () => void | Promise<void>;
  onDismiss?: () => void;
  className?: string;
  actionLabel?: string;
}) {
  const [syncing, setSyncing] = useState(false);

  if (!visible) return null;

  const handleSync = async () => {
    setSyncing(true);
    try {
      await onSyncLatest();
    } finally {
      setSyncing(false);
    }
  };

  return (
    <Alert
      tone="warning"
      title="New updates available"
      className={className}
      action={
        <div className="ui-flex ui-items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            loading={syncing}
            onClick={() => void handleSync()}
          >
            <RefreshCw className="size-ext-16" aria-hidden="true" />
            {actionLabel}
          </Button>
          {onDismiss ? (
            <Button size="sm" variant="outline" onClick={onDismiss}>
              Dismiss
            </Button>
          ) : null}
        </div>
      }
    >
      {message}
    </Alert>
  );
}
