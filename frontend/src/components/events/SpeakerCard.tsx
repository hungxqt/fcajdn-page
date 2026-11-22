import { Mic } from 'lucide-react';
import { Card } from '../ui/Card';
import type { PublicSpeakerView } from '../../types/api';

export function SpeakerCard({ speaker }: { speaker: PublicSpeakerView }) {
  return (
    <Card compact className="ui-flex ui-items-start ui-gap-4" data-slot="speaker-card">
      <span data-slot="speaker-icon" className="ui-flex size-8 shrink-0 ui-items-center justify-center rounded-lg bg-surface-muted" aria-hidden="true">
        <Mic className="size-ext-16" />
      </span>
      <div className="min-w-0">
        <h3 className="ui-m-0 break-words text-base font-semibold text-text-strong">{speaker.name}</h3>
        <p className="ui-mt-2 ui-m-0 whitespace-pre-wrap break-words text-sm text-text-muted">
          {speaker.bio || 'Speaker information will be announced soon.'}
        </p>
      </div>
    </Card>
  );
}
