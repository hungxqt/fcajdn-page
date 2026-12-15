export function pendingAttendeeQueue(eventId: string) {
  return `/admin/registrations?event_id=${encodeURIComponent(eventId)}&status=pending`;
}

export function pendingAttendeeLabel(count: number) {
  return `${count} attendee ${count === 1 ? 'application' : 'applications'} pending`;
}
