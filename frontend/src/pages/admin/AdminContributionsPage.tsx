import { useSearchParams } from "react-router-dom";
import { AdminPage, AdminPageHeader } from "../../components/admin/AdminPage";
import { useSafeAuthUser } from "../../components/admin/useSafeAuthUser";
import {
  NegativeBalancesTab,
  OperationsTab,
  RunsTab,
} from "../../components/admin/contributions/ListTabs";
import { MembersTab } from "../../components/admin/contributions/MembersTab";
import { RulesTab } from "../../components/admin/contributions/RulesTab";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import {
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from "../../components/ui/shadcn/tabs";
import {
  ensureContributionAccess,
  useContributionAccess,
} from "../../hooks/useContributionAccess";
import { useDocumentTitle } from "../../lib/useDocumentTitle";

const TABS = [
  { value: "members", label: "Members" },
  { value: "negative", label: "Negative balances" },
  { value: "operations", label: "Operations" },
  { value: "rules", label: "Rules and re-score" },
  { value: "runs", label: "Runs & queue" },
] as const;

type TabValue = (typeof TABS)[number]["value"];

function isTab(value: string | null): value is TabValue {
  return TABS.some((t) => t.value === value);
}

/** `/admin/contributions` (ADR-056, design 4.13 Admin page). Needs a `contributions.*` capability. */
export function AdminContributionsPage() {
  useDocumentTitle("Contributions");
  const user = useSafeAuthUser();
  const access = useContributionAccess();
  const [searchParams, setSearchParams] = useSearchParams();
  const rawTab = searchParams.get("tab");
  const tab: TabValue = isTab(rawTab) ? rawTab : "members";
  const memberId = searchParams.get("member");

  const update = (next: { tab?: TabValue; member?: string | null }) => {
    const params = new URLSearchParams(searchParams);
    if (next.tab) {
      if (next.tab === "members") params.delete("tab");
      else params.set("tab", next.tab);
    }
    if (next.member !== undefined) {
      if (next.member) params.set("member", next.member);
      else params.delete("member");
    }
    setSearchParams(params);
  };

  const openMember = (id: string | null) => update({ tab: "members", member: id });

  const header = (
    <AdminPageHeader
      title="Contributions"
      description="Community contribution ledger: member points, manual awards and corrections, rules, and the backfill and repair runs."
    />
  );

  if (access.status === "idle" || access.status === "loading") {
    return <LoadingState label="Loading contribution access..." />;
  }

  if (access.status === "failed") {
    return (
      <AdminPage>
        {header}
        <Alert
          tone="destructive"
          title="Could not load your contribution access"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                if (user) void ensureContributionAccess(user.id);
              }}
            >
              Try again
            </Button>
          }
        >
          Check your connection and try again.
        </Alert>
      </AdminPage>
    );
  }

  if (!access.hasAny) {
    return (
      <AdminPage>
        {header}
        <EmptyState
          title="No access"
          description="This page needs a contribution role (view, manage or configure). An admin who manages contribution access can grant it with the contribution_access task."
        />
      </AdminPage>
    );
  }

  return (
    <AdminPage>
      {header}
      <Tabs
        value={tab}
        activationMode="manual"
        onValueChange={(value) => {
          if (isTab(value)) update({ tab: value });
        }}
      >
        <div className="overflow-x-auto">
          <TabsList aria-label="Contribution tools">
            {TABS.map((t) => (
              <TabsTrigger key={t.value} value={t.value} className="flex-none whitespace-nowrap">
                {t.label}
              </TabsTrigger>
            ))}
          </TabsList>
        </div>
        <TabsContent value="members">
          <MembersTab memberId={memberId} canManage={access.canManage} onOpenMember={openMember} />
        </TabsContent>
        <TabsContent value="negative">
          <NegativeBalancesTab onOpenMember={openMember} />
        </TabsContent>
        <TabsContent value="operations">
          <OperationsTab canManage={access.canManage} onOpenMember={openMember} />
        </TabsContent>
        <TabsContent value="rules">
          <RulesTab canConfigure={access.canConfigure} />
        </TabsContent>
        <TabsContent value="runs">
          <RunsTab />
        </TabsContent>
      </Tabs>
    </AdminPage>
  );
}
