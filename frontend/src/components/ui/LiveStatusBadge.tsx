import { useRealtime } from '../../context/RealtimeContext';
import type { ConnectionStatus } from '../../lib/eventStream';
import type { RealtimeModuleKey } from '../../lib/realtimeApi';
import type { StatusTone } from '../../lib/statusTone';
import { StatusPill } from './StatusPill';

function statusToPresentation(status: ConnectionStatus): {
  tone: StatusTone;
  label: string;
} | null {
  switch (status) {
    case 'live':
      return { tone: 'success', label: 'Live' };
    case 'connecting':
    case 'reconnecting':
      return { tone: 'warning', label: 'Reconnecting' };
    case 'offline':
      return { tone: 'error', label: 'Offline' };
    case 'paused':
      return { tone: 'neutral', label: 'Paused' };
    case 'disabled':
    default:
      return null;
  }
}

export function LiveStatusBadge({
  module,
  showWhenPaused = true,
}: {
  module?: RealtimeModuleKey;
  showWhenPaused?: boolean;
}) {
  const { config, status, isModuleEnabled } = useRealtime();
  const active = module ? isModuleEnabled(module) : config.enabled;
  if (!active || status === 'disabled') {
    return null;
  }
  if (!showWhenPaused && status === 'paused') {
    return null;
  }

  const presentation = statusToPresentation(status);
  if (!presentation) {
    return null;
  }

  return (
    <StatusPill tone={presentation.tone}>
      <span>{presentation.label}</span>
    </StatusPill>
  );
}
