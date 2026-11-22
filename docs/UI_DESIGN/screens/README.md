# FCAJ screen-spec component inventory

These implementation-ready specs follow `DESIGN.md`, `tokens.json`, `design/soul.md`, and fixed decisions #1–#8 in `.agent-team/steering/decisions.md`. Paths below are intended creation locations; compose from shadcn primitives in `frontend/src/components/ui/`, never duplicate a purpose.

| Component | Create at | Phase builds | Reused by |
|---|---|---:|---|
| `SkipLink` | `frontend/src/components/layout/SkipLink.tsx` | 3 | all shells |
| `TopNav` | `frontend/src/components/layout/TopNav.tsx` | 3 | public/member shell |
| `MobileBottomNav` | `frontend/src/components/layout/MobileBottomNav.tsx` | 3 | public/member mobile routes |
| `AdminSidebar` | `frontend/src/components/admin/AdminSidebar.tsx` | 3 | all admin routes |
| `EventSubNav` | `frontend/src/components/admin/EventSubNav.tsx` | 3 | event-scoped admin routes |
| `CommunityHeaderBar` | `frontend/src/components/events/CommunityHeaderBar.tsx` | 4 | `/` |
| `UpcomingTicketBanner` | `frontend/src/components/tickets/UpcomingTicketBanner.tsx` | 5 | `/me`, home when member data exists |
| `QuickFilterBar` | `frontend/src/components/events/QuickFilterBar.tsx` | 4 | `/events`, admin tables where compatible |
| `DateGroupedEventList` | `frontend/src/components/events/DateGroupedEventList.tsx` | 4 | `/events`, home feed |
| `EventRowCard` | `frontend/src/components/events/EventRowCard.tsx` | 4 | `/events`, home feed |
| `EventActionCard` | `frontend/src/components/events/EventActionCard.tsx` | 4 | event detail |
| `CapacityMeter` | `frontend/src/components/events/CapacityMeter.tsx` | 4 | event detail, event admin detail |
| `AgendaList` | `frontend/src/components/events/AgendaList.tsx` | 4 | event detail |
| `SpeakerCard` | `frontend/src/components/events/SpeakerCard.tsx` | 4 | event detail |
| `StickyRegisterBar` | `frontend/src/components/events/StickyRegisterBar.tsx` | 4 | mobile event detail |
| `RegistrationDrawer` | `frontend/src/components/events/RegistrationDrawer.tsx` | 4 | attendee application where invoked from detail |
| `SpeakerWizardStepper` | `frontend/src/components/submissions/SpeakerWizardStepper.tsx` | 4 | speaker apply route |
| `StatusBadge` | `frontend/src/components/ui/StatusBadge.tsx` | 2 | phases 3–6 |
| `TicketCard` | `frontend/src/components/tickets/TicketCard.tsx` | 5 | participations/history |
| `QRCodePanel` | `frontend/src/components/tickets/QRCodePanel.tsx` | 5 | ticket hero/detail |
| `ActiveTicketHero` | `frontend/src/components/tickets/ActiveTicketHero.tsx` | 5 | `/me`, ticket deep link |
| `DataTable` | `frontend/src/components/admin/DataTable.tsx` | 6 | all admin list screens |
| `ApprovalSplitWorkbench` | `frontend/src/components/admin/ApprovalSplitWorkbench.tsx` | 6 | registrations, waitlist, review |
| `ApplicantInspectorPanel` | `frontend/src/components/admin/ApplicantInspectorPanel.tsx` | 6 | approval workbenches |
| `BulkActionBar` | `frontend/src/components/admin/BulkActionBar.tsx` | 6 | DataTable selections |
| `OutboxConfirmDialog` | `frontend/src/components/admin/OutboxConfirmDialog.tsx` | 6 | bulk review and notifications |
| `QrScannerView` | `frontend/src/components/check-in/QrScannerView.tsx` | 6 | admin check-in |

## Primitive dependency rule
Phase 2 owns shadcn-compatible `Button`, `Card`, `Input`, `Textarea`, `Select`, `Checkbox`, `Dialog`, `Sheet`, `Popover`, `DropdownMenu`, `Tabs`, `Accordion`, `Toast`, and `Tooltip` under `frontend/src/components/ui/`. Components above consume them and expose the state contract in `DESIGN.md`: default, hover, focus-visible, active, disabled, loading, error; data components also include empty/loading/error/long-content states.

## New tokens
None. The screen specs use only existing tokens in `docs/UI_DESIGN/tokens.json`.
