const QUEUE_PATH = '/admin/registrations';

type QueuePosition = { id: string; index: number; scrollY: number };
type QueueReturn = QueuePosition & { search: string };

const allowedValues: Record<string, RegExp> = {
  event_id: /\S/,
  status: /^(all|pending|registered|rejected|revoked|cancelled)$/,
  stale_hours: /^\d+$/,
  q: /\S/,
  sort: /^(applied_at|-applied_at|links_first)$/,
  occupation_status: /^(student|working)$/,
  cloud_experience_band: /^(lt_1|1_3|3_5|gt_5)$/,
  has_links: /^(true|false)$/,
  page: /^[1-9]\d*$/,
};

let previousQueue: { key: string; position: QueueReturn } | undefined;

export function rememberQueuePosition(key: string, search: string, position: QueuePosition) {
  const queue = { ...position, search };
  previousQueue = { key, position: queue };
  return { queue };
}

export function readQueuePosition(state: unknown): QueueReturn | undefined {
  const queue = (state as { queue?: Partial<QueueReturn> } | null)?.queue;
  if (
    !queue || typeof queue.search !== 'string' || typeof queue.id !== 'string' ||
    typeof queue.index !== 'number' || !Number.isSafeInteger(queue.index) || queue.index < 0 ||
    typeof queue.scrollY !== 'number' || !Number.isFinite(queue.scrollY) || queue.scrollY < 0
  ) return;
  return { id: queue.id, search: queue.search, index: queue.index, scrollY: queue.scrollY };
}

export function queueReturnLocation(state: unknown) {
  const queue = readQueuePosition(state);
  const params = new URLSearchParams(queue?.search);
  const search = new URLSearchParams();
  for (const [name, pattern] of Object.entries(allowedValues)) {
    const value = params.get(name);
    if (value && pattern.test(value)) search.set(name, value);
  }
  const staleHours = Number(search.get('stale_hours'));
  if (staleHours < 1 || staleHours > 720) search.delete('stale_hours');
  if (!Number.isSafeInteger(Number(search.get('page')))) search.delete('page');
  return {
    to: { pathname: QUEUE_PATH, search: search.toString() },
    state: queue ? { queue: { ...queue, search: search.toString() } } : undefined,
  };
}

export function takeQueuePosition(key: string, search: string, state: unknown, isBack: boolean) {
  const normalizedSearch = new URLSearchParams(search).toString();
  const matchesSearch = (position: QueueReturn) =>
    new URLSearchParams(position.search).toString() === normalizedSearch;
  if (isBack && previousQueue?.key === key && matchesSearch(previousQueue.position)) {
    const position = previousQueue.position;
    previousQueue = undefined;
    return position;
  }

  const position = readQueuePosition(state);
  if (position && matchesSearch(position)) {
    if (!isBack) previousQueue = undefined;
    return position;
  }
}
