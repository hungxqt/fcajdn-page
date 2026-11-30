import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import { useSafeAuthUser } from "../../../components/admin/useSafeAuthUser";

export function EventPersonName({ id, name }: { id?: string | null; name: string }) {
  const user = useSafeAuthUser();
  return id && user?.role === "admin" ? (
    <Link className="block truncate link-underline" title={name} to={`/admin/users/${encodeURIComponent(id)}`}>
      {name}
    </Link>
  ) : <span className="block truncate" title={name}>{name}</span>;
}

export function EventMobileRow({ title, subtitle, status, summary, details, actions, selection }: {
  title: ReactNode;
  subtitle?: ReactNode;
  status: ReactNode;
  summary?: string;
  details?: ReactNode;
  actions: ReactNode;
  selection?: ReactNode;
}) {
  return (
    <article className="grid min-w-0 gap-1 rounded-md border border-solid border-border-hairline bg-surface-base p-2.5">
      <div className="flex min-w-0 items-center gap-2">
        {selection}
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-semibold text-text-strong">{title}</div>
          {subtitle ? <div className="truncate text-xs text-text-muted">{subtitle}</div> : null}
        </div>
        {status}
      </div>
      {summary ? <div className="min-w-0 truncate text-xs text-text-muted" title={summary}>{summary}</div> : null}
      <div className="flex min-w-0 flex-wrap items-start gap-x-2 gap-y-1">
        {actions}
        {details ? (
          <details className="min-w-0 flex-1 text-xs text-text-muted">
            <summary className="min-h-control-sm cursor-pointer py-2 font-medium">More details</summary>
            <div className="wrap-anywhere">{details}</div>
          </details>
        ) : null}
      </div>
    </article>
  );
}
