import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "@/lib/utils";
import { Label } from "../ui/Label";

export function AdminPage({
  className,
  ...props
}: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "ui-flex-col ui-gap-6 min-w-0 text-text-default",
        className,
      )}
      data-slot="admin-page"
      {...props}
    />
  );
}

export function AdminPageHeader({
  title,
  description,
  actions,
  meta,
  titleRef,
}: {
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  meta?: ReactNode;
  titleRef?: React.Ref<HTMLHeadingElement>;
}) {
  return (
    <header className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
      <div className="min-w-0">
        <h1
          ref={titleRef}
          tabIndex={titleRef ? -1 : undefined}
          className="ui-m-0 text-2xl font-semibold leading-heading tracking-heading text-text-strong outline-none sm:text-5xl"
        >
          {title}
        </h1>
        {description ? (
          <p className="ui-m-0 ui-mt-2 max-w-3xl text-base text-text-muted">
            {description}
          </p>
        ) : null}
        {meta ? (
          <div className="ui-mt-2 text-sm text-text-muted tabular-nums">
            {meta}
          </div>
        ) : null}
      </div>
      {actions ? (
        <div className="ui-flex ui-flex-wrap ui-gap-2 shrink-0">{actions}</div>
      ) : null}
    </header>
  );
}

export function AdminFilterBar({
  children,
  gridClassName,
}: {
  children: ReactNode;
  gridClassName?: string;
}) {
  return (
    <section
      aria-label="Bộ lọc"
      className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card"
      data-slot="admin-filter-bar"
    >
      <div
        className={cn(
          "grid min-w-0 grid-cols-1 ui-gap-4 md:grid-cols-2 xl:grid-cols-4",
          gridClassName,
        )}
      >
        {children}
      </div>
    </section>
  );
}

export function AdminFilterField({
  label,
  htmlFor,
  children,
  className,
}: {
  label: string;
  htmlFor: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("ui-flex-col ui-gap-2 min-w-0", className)}>
      <Label htmlFor={htmlFor}>{label}</Label>
      {children}
    </div>
  );
}

export function AdminTableRegion({
  label,
  children,
  className,
}: {
  label: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      role="region"
      aria-label={label}
      tabIndex={0}
      className={cn(
        "ui-focus-region min-w-0 overflow-x-auto rounded-md border border-solid border-border-hairline bg-surface-base shadow-card",
        className,
      )}
      data-slot="admin-table-region"
    >
      {children}
    </div>
  );
}

export function AdminMobileCard({
  title,
  subtitle,
  status,
  summary,
  details,
  actions,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  status?: ReactNode;
  summary?: ReactNode;
  details?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <article className="ui-flex-col ui-gap-4 min-w-0 rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card">
      <div className="ui-flex ui-items-start ui-justify-between ui-gap-3 min-w-0">
        <div className="min-w-0">
          <h2 className="ui-m-0 break-words text-lg font-semibold leading-heading text-text-strong">
            {title}
          </h2>
          {subtitle ? (
            <div className="break-words pt-1 text-sm text-text-muted">
              {subtitle}
            </div>
          ) : null}
        </div>
        {status ? <div className="shrink-0">{status}</div> : null}
      </div>
      {summary ? (
        <div className="text-sm text-text-default">{summary}</div>
      ) : null}
      {details ? (
        <details className="rounded-md border border-solid border-border-hairline bg-surface-muted px-4 py-3 text-sm text-text-muted">
          <summary className="ui-flex ui-items-center min-h-7 cursor-pointer font-medium text-text-default outline-none focus-visible:shadow-focus">
            Xem thêm chi tiết
          </summary>
          <div className="pt-3">{details}</div>
        </details>
      ) : null}
      {actions ? (
        <div className="ui-flex ui-flex-wrap ui-gap-2">{actions}</div>
      ) : null}
    </article>
  );
}

export function AdminMetricList({ children }: { children: ReactNode }) {
  return (
    <dl className="ui-m-0 ui-flex-col ui-gap-3 tabular-nums">{children}</dl>
  );
}

export function AdminMetric({
  label,
  value,
  danger = false,
}: {
  label: ReactNode;
  value: ReactNode;
  danger?: boolean;
}) {
  return (
    <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
      <dt className="text-sm text-text-muted">{label}</dt>
      <dd
        className={cn(
          "ui-m-0 text-right text-sm font-semibold",
          danger ? "text-status-error-text" : "text-text-strong",
        )}
      >
        {value}
      </dd>
    </div>
  );
}
