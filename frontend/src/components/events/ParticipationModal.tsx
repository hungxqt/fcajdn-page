import { Mic, Ticket } from 'lucide-react';
import { Modal } from '../ui/Modal';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Card } from '../ui/Card';

export function ParticipationModal({ open, eventTitle, canAttend, canSpeak, registering, onClose, onRegisterAttendee, onGoApplySpeaker }: {
  open: boolean; eventTitle: string; canAttend: boolean; canSpeak: boolean; registering: boolean;
  onClose: () => void; onRegisterAttendee: () => void; onGoApplySpeaker: () => void;
}) {
  return (
    <Modal open={open} title="Choose a participation role" onClose={() => !registering && onClose()} footer={<Button variant="secondary" onClick={onClose} disabled={registering}>Close</Button>}>
      <div className="ui-flex ui-flex-col ui-gap-4">
        <p className="ui-m-0 text-text-muted"><strong className="text-text-strong">{eventTitle}</strong> accepts separate attendee applications and speaker proposals.</p>
        <Alert tone="info">You may submit both applications. Each is reviewed independently.</Alert>
        {canAttend ? <Card compact className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-4"><div className="min-w-0"><p className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Ticket className="size-ext-16" aria-hidden="true" />Attendee</p><p className="ui-mt-2 ui-m-0 text-sm text-text-muted">Submit an application for admin review.</p></div><Button onClick={onRegisterAttendee} loading={registering}>Register</Button></Card> : null}
        {canSpeak ? <Card compact className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-4"><div className="min-w-0"><p className="ui-m-0 ui-flex ui-items-center ui-gap-2 font-semibold"><Mic className="size-ext-16" aria-hidden="true" />Speaker</p><p className="ui-mt-2 ui-m-0 text-sm text-text-muted">Submit your talk in the three-step form.</p></div><Button variant="outline" onClick={onGoApplySpeaker} disabled={registering}>Submit a talk</Button></Card> : null}
      </div>
    </Modal>
  );
}
