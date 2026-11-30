import { Link } from 'react-router-dom';

export function ParticipantName({ name, userId }: { name: string; userId?: string }) {
  const nameClass = 'block min-w-0 truncate font-semibold text-text-strong';
  return userId ? (
    <Link
      to={`/admin/users/${encodeURIComponent(userId)}`}
      title={name}
      className={`${nameClass} rounded-sm underline underline-offset-2 outline-hidden hover:text-text-default focus-visible:shadow-focus`}
    >
      {name}
    </Link>
  ) : <span className={nameClass} title={name}>{name}</span>;
}
