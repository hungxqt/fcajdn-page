import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import {
  CheckCircle2,
  Gift,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Button } from '../ui/Button';
import { Checkbox } from '../ui/Checkbox';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { NativeSelect } from '../ui/NativeSelect';
import { TextareaField, TextInput } from '../ui/FormFields';
import { Label } from '../ui/Label';
import { Modal } from '../ui/Modal';
import { StatusPill } from '../ui/StatusPill';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  archiveLuckyDrawPrize,
  claimLuckyDrawWinner,
  createLuckyDrawPrize,
  executeLuckyDraw,
  forfeitLuckyDrawWinner,
  formatLuckyDrawTime,
  generateDrawRequestId,
  getLuckyDrawOverview,
  syncLocalOfflineCheckIns,
  updateLuckyDrawPrize,
  winnerStatusLabel,
  winnerStatusTone,
} from '../../lib/luckyDrawApi';
import { getOfflinePackSummary, type OfflinePackSummary } from '../../lib/offlineCheckInStore';
import type {
  EventStatus,
  LuckyDrawOverviewView,
  LuckyDrawPrizeView,
  LuckyDrawWinnerView,
} from '../../types/api';

interface PrizeFormState {
  title: string;
  description: string;
  quantity: string;
  displayOrder: string;
  excludeStaff: boolean;
  excludeSpeakers: boolean;
  excludePriorWinners: boolean;
}

const DEFAULT_FORM_STATE: PrizeFormState = {
  title: '',
  description: '',
  quantity: '1',
  displayOrder: '0',
  excludeStaff: true,
  excludeSpeakers: false,
  excludePriorWinners: true,
};

function toFormState(prize: LuckyDrawPrizeView): PrizeFormState {
  return {
    title: prize.title,
    description: prize.description ?? '',
    quantity: String(prize.quantity),
    displayOrder: String(prize.display_order),
    excludeStaff: prize.exclude_staff,
    excludeSpeakers: prize.exclude_speakers,
    excludePriorWinners: prize.exclude_prior_event_winners,
  };
}

interface PrizeFormModalProps {
  open: boolean;
  editingPrize: LuckyDrawPrizeView | null;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onSubmit: (state: PrizeFormState) => Promise<void>;
}

function PrizeFormModal({
  open,
  editingPrize,
  busy,
  error,
  onClose,
  onSubmit,
}: PrizeFormModalProps) {
  const titleId = useId();
  const descId = useId();
  const qtyId = useId();
  const orderId = useId();
  const exStaffId = useId();
  const exSpeakerId = useId();
  const exPriorId = useId();
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);

  const [form, setForm] = useState<PrizeFormState>(DEFAULT_FORM_STATE);
  const [formError, setFormError] = useState<string | null>(null);
  const [prevSession, setPrevSession] = useState(`${open}:${editingPrize?.id ?? 'new'}`);

  const nextSession = `${open}:${editingPrize?.id ?? 'new'}`;
  if (nextSession !== prevSession) {
    setPrevSession(nextSession);
    setFormError(null);
    setForm(editingPrize ? toFormState(editingPrize) : DEFAULT_FORM_STATE);
  }

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    const trimmedTitle = form.title.trim();
    if (trimmedTitle.length < 1 || trimmedTitle.length > 120) {
      setFormError('Prize title must be between 1 and 120 characters.');
      return;
    }
    if (form.description.trim().length > 300) {
      setFormError('Prize description must not exceed 300 characters.');
      return;
    }
    const qtyNum = Number.parseInt(form.quantity, 10);
    if (!Number.isFinite(qtyNum) || qtyNum < 1 || qtyNum > 100) {
      setFormError('Quantity must be a whole number between 1 and 100.');
      return;
    }
    const orderNum = Number.parseInt(form.displayOrder, 10);
    if (!Number.isFinite(orderNum) || orderNum < 0 || orderNum > 10000) {
      setFormError('Display order must be between 0 and 10,000.');
      return;
    }
    setFormError(null);
    void onSubmit(form);
  };

  const displayError = formError ?? error;

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!busy) onClose();
      }}
      title={editingPrize ? 'Edit prize category' : 'Add prize category'}
      initialFocusRef={cancelBtnRef}
      footer={
        <>
          <Button ref={cancelBtnRef} variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button type="submit" form="lucky-draw-prize-form" loading={busy}>
            {editingPrize ? 'Save changes' : 'Create prize'}
          </Button>
        </>
      }
    >
      <form
        id="lucky-draw-prize-form"
        className="ui-flex ui-flex-col ui-gap-4"
        onSubmit={handleSubmit}
        noValidate
      >
        {displayError ? <Alert tone="destructive">{displayError}</Alert> : null}

        <TextInput
          id={titleId}
          label="Prize title"
          required
          maxLength={120}
          placeholder="e.g., AWS Credits Voucher"
          value={form.title}
          onChange={(e) => setForm((prev) => ({ ...prev, title: e.target.value }))}
          disabled={busy}
        />

        <TextareaField
          id={descId}
          label="Description (optional)"
          maxLength={300}
          rows={2}
          placeholder="Swag specs or redemption instructions"
          value={form.description}
          onChange={(e) => setForm((prev) => ({ ...prev, description: e.target.value }))}
          disabled={busy}
        />

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <TextInput
            id={qtyId}
            label="Planned winners"
            type="number"
            min={1}
            max={100}
            required
            value={form.quantity}
            onChange={(e) => setForm((prev) => ({ ...prev, quantity: e.target.value }))}
            disabled={busy}
          />
          <TextInput
            id={orderId}
            label="Display order"
            type="number"
            min={0}
            max={10000}
            value={form.displayOrder}
            onChange={(e) => setForm((prev) => ({ ...prev, displayOrder: e.target.value }))}
            disabled={busy}
          />
        </div>

        <fieldset className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline p-4">
          <legend className="px-1 text-xs font-semibold text-text-muted">Eligibility exclusions</legend>

          <div className="ui-flex ui-items-center ui-gap-3">
            <Checkbox
              id={exStaffId}
              checked={form.excludeStaff}
              onCheckedChange={(checked) =>
                setForm((prev) => ({ ...prev, excludeStaff: Boolean(checked) }))
              }
              disabled={busy}
            />
            <Label htmlFor={exStaffId}>Exclude global admins & active event staff</Label>
          </div>

          <div className="ui-flex ui-items-center ui-gap-3">
            <Checkbox
              id={exSpeakerId}
              checked={form.excludeSpeakers}
              onCheckedChange={(checked) =>
                setForm((prev) => ({ ...prev, excludeSpeakers: Boolean(checked) }))
              }
              disabled={busy}
            />
            <Label htmlFor={exSpeakerId}>Exclude approved speakers & co-speakers</Label>
          </div>

          <div className="ui-flex ui-items-center ui-gap-3">
            <Checkbox
              id={exPriorId}
              checked={form.excludePriorWinners}
              onCheckedChange={(checked) =>
                setForm((prev) => ({ ...prev, excludePriorWinners: Boolean(checked) }))
              }
              disabled={busy}
            />
            <Label htmlFor={exPriorId}>Exclude attendees who already won another prize at this event</Label>
          </div>
        </fieldset>
      </form>
    </Modal>
  );
}

interface ForfeitModalProps {
  winner: LuckyDrawWinnerView | null;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onSubmit: (winner: LuckyDrawWinnerView, reason: string, redraw: boolean) => Promise<void>;
}

function ForfeitWinnerModal({ winner, busy, error, onClose, onSubmit }: ForfeitModalProps) {
  const reasonId = useId();
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);
  const [reason, setReason] = useState('Not present in room');
  const [prevKey, setPrevKey] = useState(winner?.winner_pid ?? '');

  if ((winner?.winner_pid ?? '') !== prevKey) {
    setPrevKey(winner?.winner_pid ?? '');
    setReason('Not present in room');
  }

  return (
    <Modal
      open={Boolean(winner)}
      size="sm"
      onClose={() => {
        if (!busy) onClose();
      }}
      title="Mark winner absent"
      initialFocusRef={cancelBtnRef}
      footer={
        <>
          <Button ref={cancelBtnRef} variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          {winner ? (
            <>
              <Button
                variant="outline"
                loading={busy}
                onClick={() => void onSubmit(winner, reason.trim(), false)}
              >
                Mark absent only
              </Button>
              <Button
                loading={busy}
                onClick={() => void onSubmit(winner, reason.trim(), true)}
              >
                Absent & redraw now
              </Button>
            </>
          ) : null}
        </>
      }
    >
      {winner ? (
        <div className="ui-flex ui-flex-col ui-gap-3">
          {error ? <Alert tone="destructive">{error}</Alert> : null}
          <p className="m-0 text-sm text-text-default">
            Marking <strong className="text-text-strong">{winner.display_name}</strong> (Ticket …
            {winner.ticket_suffix}) absent preserves this draw record in history and prevents them
            from winning <strong className="text-text-strong">{winner.prize_title}</strong> again.
          </p>
          <TextInput
            id={reasonId}
            label="Reason (optional)"
            maxLength={200}
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            disabled={busy}
          />
        </div>
      ) : null}
    </Modal>
  );
}

export interface AdminEventLuckyDrawTabProps {
  eventId: string;
  eventTitle: string;
  eventStatus: EventStatus;
}

export function AdminEventLuckyDrawTab({
  eventId,
  eventTitle,
  eventStatus,
}: AdminEventLuckyDrawTabProps) {
  const [overview, setOverview] = useState<LuckyDrawOverviewView | null>(null);
  const [offlineSummary, setOfflineSummary] = useState<OfflinePackSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionStatus, setActionStatus] = useState<string | null>(null);
  const [syncingOffline, setSyncingOffline] = useState(false);

  const [prizeModalOpen, setPrizeModalOpen] = useState(false);
  const [editingPrize, setEditingPrize] = useState<LuckyDrawPrizeView | null>(null);
  const [savingPrize, setSavingPrize] = useState(false);
  const [prizeModalError, setPrizeModalError] = useState<string | null>(null);

  const [archivingPrize, setArchivingPrize] = useState<LuckyDrawPrizeView | null>(null);
  const [archiveBusy, setArchiveBusy] = useState(false);

  const [drawCountByPrize, setDrawCountByPrize] = useState<Record<string, number>>({});
  const [drawingPrizeId, setDrawingPrizeId] = useState<string | null>(null);
  const pendingDrawRequestsRef = useRef<Record<string, string>>({});

  const [claimingWinnerId, setClaimingWinnerId] = useState<string | null>(null);
  const [forfeitTarget, setForfeitTarget] = useState<LuckyDrawWinnerView | null>(null);
  const [forfeitBusy, setForfeitBusy] = useState(false);
  const [forfeitError, setForfeitError] = useState<string | null>(null);
  const overviewRef = useRef(overview);
  useEffect(() => {
    overviewRef.current = overview;
  }, [overview]);

  const refreshData = useCallback(async (signal?: AbortSignal, silent = false) => {
    const skipSpinner = silent && overviewRef.current !== null;
    try {
      const [ov, offline] = await Promise.all([
        getLuckyDrawOverview(eventId, signal),
        getOfflinePackSummary(eventId).catch(() => null),
      ]);
      if (signal?.aborted) return;
      setLoadError(null);
      setOverview(ov);
      setOfflineSummary(offline);
    } catch (err) {
      if (signal?.aborted) return;
      if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (!signal?.aborted && !skipSpinner) {
        setLoading(false);
      }
    }
  }, [eventId]);

  useEventStream({
    module: 'realtime.live_qa',
    topics: [`event:${eventId}:lucky_draw`],
    onEvent: () => void refreshData(undefined, true),
    onResync: () => void refreshData(undefined, true),
  });

  useEventStream({
    module: 'realtime.checkin',
    topics: [`event:${eventId}:checkins`],
    onEvent: () => void refreshData(undefined, true),
    onResync: () => void refreshData(undefined, true),
  });

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void Promise.all([
      getLuckyDrawOverview(eventId, signal),
      getOfflinePackSummary(eventId).catch(() => null),
    ])
      .then(([ov, offline]) => {
        if (signal.aborted) return;
        setLoadError(null);
        setOverview(ov);
        setOfflineSummary(offline);
        setLoading(false);
      })
      .catch((err: unknown) => {
        if (signal.aborted) return;
        setLoadError(getFriendlyErrorMessage(err));
        setLoading(false);
      });
    return () => controller.abort();
  }, [eventId]);

  const handleSyncOffline = async () => {
    setSyncingOffline(true);
    setActionError(null);
    setActionStatus(null);
    try {
      const { syncedCount, summary } = await syncLocalOfflineCheckIns(eventId);
      setOfflineSummary(summary);
      setActionStatus(
        syncedCount > 0
          ? `Synced ${syncedCount} offline check-in${syncedCount === 1 ? '' : 's'}.`
          : 'No pending offline check-ins remain.',
      );
      await refreshData();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSyncingOffline(false);
    }
  };

  const handleQuickPreset = async (quantity: number) => {
    setActionError(null);
    setActionStatus(null);
    setSavingPrize(true);
    const existingCount = overview?.prizes.length ?? 0;
    try {
      await createLuckyDrawPrize(eventId, {
        title: `Community Swag #${existingCount + 1} (${quantity} Winner${quantity === 1 ? '' : 's'})`,
        quantity,
        display_order: existingCount,
        exclude_staff: true,
        exclude_speakers: false,
        exclude_prior_event_winners: true,
      });
      setActionStatus(`Added ${quantity}-winner prize category.`);
      await refreshData();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingPrize(false);
    }
  };

  const handleSavePrize = async (state: PrizeFormState) => {
    setSavingPrize(true);
    setPrizeModalError(null);
    const qty = Number.parseInt(state.quantity, 10);
    const displayOrder = Number.parseInt(state.displayOrder, 10);
    const desc = state.description.trim();
    try {
      if (editingPrize) {
        await updateLuckyDrawPrize(eventId, editingPrize.id, {
          title: state.title.trim(),
          description: desc.length > 0 ? desc : null,
          quantity: qty,
          display_order: displayOrder,
          exclude_staff: state.excludeStaff,
          exclude_speakers: state.excludeSpeakers,
          exclude_prior_event_winners: state.excludePriorWinners,
        });
        setActionStatus(`Updated prize "${state.title.trim()}".`);
      } else {
        await createLuckyDrawPrize(eventId, {
          title: state.title.trim(),
          description: desc.length > 0 ? desc : null,
          quantity: qty,
          display_order: displayOrder,
          exclude_staff: state.excludeStaff,
          exclude_speakers: state.excludeSpeakers,
          exclude_prior_event_winners: state.excludePriorWinners,
        });
        setActionStatus(`Created prize "${state.title.trim()}".`);
      }
      setPrizeModalOpen(false);
      setEditingPrize(null);
      await refreshData();
    } catch (err) {
      setPrizeModalError(getFriendlyErrorMessage(err));
    } finally {
      setSavingPrize(false);
    }
  };

  const handleArchiveConfirm = async () => {
    if (!archivingPrize) return;
    setArchiveBusy(true);
    setActionError(null);
    try {
      await archiveLuckyDrawPrize(eventId, archivingPrize.id);
      setActionStatus(`Archived prize "${archivingPrize.title}".`);
      setArchivingPrize(null);
      await refreshData();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
      setArchivingPrize(null);
    } finally {
      setArchiveBusy(false);
    }
  };

  const handleDraw = async (prize: LuckyDrawPrizeView) => {
    if (drawingPrizeId) return;
    const count = Math.min(
      Math.max(1, drawCountByPrize[prize.id] ?? 1),
      Math.max(1, Math.min(10, prize.remaining_slots)),
    );
    const drawRequestId =
      pendingDrawRequestsRef.current[prize.id] ?? generateDrawRequestId();
    pendingDrawRequestsRef.current[prize.id] = drawRequestId;

    setDrawingPrizeId(prize.id);
    setActionError(null);
    setActionStatus(null);
    try {
      const result = await executeLuckyDraw(eventId, prize.id, {
        draw_request_id: drawRequestId,
        count,
      });
      delete pendingDrawRequestsRef.current[prize.id];
      const names = result.winners
        .map((w) => `${w.display_name} (…${w.ticket_suffix})`)
        .join(', ');
      setActionStatus(
        `${result.prize.title} Round #${result.winners[0]?.round_number ?? 1}: ${names}`,
      );
      await refreshData();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDrawingPrizeId(null);
    }
  };

  const handleClaim = async (winner: LuckyDrawWinnerView) => {
    setClaimingWinnerId(winner.winner_pid);
    setActionError(null);
    setActionStatus(null);
    try {
      await claimLuckyDrawWinner(eventId, winner.winner_pid);
      setActionStatus(`Marked ${winner.display_name} as claimed.`);
      await refreshData();
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setClaimingWinnerId(null);
    }
  };

  const handleForfeitSubmit = async (
    winner: LuckyDrawWinnerView,
    reason: string,
    redraw: boolean,
  ) => {
    setForfeitBusy(true);
    setForfeitError(null);
    try {
      const res = await forfeitLuckyDrawWinner(eventId, winner.winner_pid, {
        reason: reason || null,
        redraw_immediately: redraw,
        redraw_request_id: redraw ? generateDrawRequestId() : null,
      });
      setForfeitTarget(null);
      if (res.replacement_winner) {
        setActionStatus(
          `Marked ${res.forfeited_winner.display_name} absent and drew replacement ${res.replacement_winner.display_name} (…${res.replacement_winner.ticket_suffix}).`,
        );
      } else {
        setActionStatus(`Marked ${res.forfeited_winner.display_name} absent.`);
      }
      await refreshData();
    } catch (err) {
      setForfeitError(getFriendlyErrorMessage(err));
    } finally {
      setForfeitBusy(false);
    }
  };

  if (loading) {
    return <LoadingState label="Loading lucky draw setup..." />;
  }

  if (loadError || !overview) {
    return (
      <Alert
        tone="destructive"
        action={
          <Button size="sm" variant="outline" onClick={() => void refreshData()}>
            Retry
          </Button>
        }
      >
        {loadError || 'Unable to load lucky draw data.'}
      </Alert>
    );
  }

  const drawEligibleStatus = eventStatus === 'published' || eventStatus === 'completed';
  const winnerCountByPrize = new Map<string, number>();
  for (const w of overview.winners) {
    winnerCountByPrize.set(w.prize_id, (winnerCountByPrize.get(w.prize_id) ?? 0) + 1);
  }

  return (
    <div className="ui-flex ui-flex-col ui-gap-5">
      {/* Check-in readiness & projector launch */}
      <Card>
        <div className="ui-flex flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div className="min-w-0 flex-1">
            <h2 className="m-0 text-lg font-semibold text-text-strong">
              Lucky Draw & Swag Picker
            </h2>
            <p className="mt-1 mb-0 text-sm text-text-muted">
              CSPRNG selection strictly backed by verified check-ins for {eventTitle}. Zero
              attendee emails or private contact data appear in giveaway views.
            </p>
          </div>
          <div className="ui-flex flex-wrap ui-items-center ui-gap-2">
            <Button
              size="sm"
              variant="outline"
              onClick={() => void refreshData()}
              aria-label="Refresh lucky draw data"
            >
              <RefreshCw className="size-4" aria-hidden="true" />
              Refresh
            </Button>
            <Button asChild size="sm">
              <Link to={`/admin/events/${encodeURIComponent(eventId)}/lucky-draw/present`}>
                <Play className="size-4" aria-hidden="true" />
                Launch Presentation Mode
              </Link>
            </Button>
          </div>
        </div>

        <dl className="mt-4 mb-0 grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <dt className="text-xs text-text-subtle">Verified check-ins</dt>
            <dd className="m-0 mt-1 text-xl font-semibold text-text-strong">
              {overview.checked_in_count}
            </dd>
          </div>
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <dt className="text-xs text-text-subtle">Latest check-in</dt>
            <dd className="m-0 mt-1 text-sm font-medium text-text-strong">
              {formatLuckyDrawTime(overview.last_check_in_at)}
            </dd>
          </div>
          <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3">
            <dt className="text-xs text-text-subtle">Active event staff</dt>
            <dd className="m-0 mt-1 text-xl font-semibold text-text-strong">
              {overview.active_staff_count}
            </dd>
          </div>
        </dl>

        <p className="mt-3 mb-0 text-xs text-text-subtle">
          Tip: Ask all door check-in volunteers to tap Sync check-ins on their devices before
          starting the draw so every late arrival is included.
        </p>

        {offlineSummary && offlineSummary.pendingSyncCount > 0 ? (
          <div className="mt-4">
            <Alert
              tone="warning"
              title="Your offline check-ins are not synced yet"
              action={
                <Button
                  size="sm"
                  variant="outline"
                  loading={syncingOffline}
                  onClick={() => void handleSyncOffline()}
                >
                  Sync {offlineSummary.pendingSyncCount} offline check-in
                  {offlineSummary.pendingSyncCount === 1 ? '' : 's'}
                </Button>
              }
            >
              {offlineSummary.pendingSyncCount} check-in
              {offlineSummary.pendingSyncCount === 1 ? '' : 's'} you recorded offline on this device have not been
              uploaded to the verified pool yet.
            </Alert>
          </div>
        ) : null}

        {!drawEligibleStatus ? (
          <div className="mt-4">
            <Alert tone="warning">
              Publish the event before drawing winners. You can configure prize categories now.
            </Alert>
          </div>
        ) : overview.checked_in_count === 0 ? (
          <div className="mt-4">
            <Alert
              tone="info"
              action={
                <Button asChild size="sm" variant="outline">
                  <Link to={`/admin/check-in?event_id=${encodeURIComponent(eventId)}`}>
                    Open check-in desk
                  </Link>
                </Button>
              }
            >
              No attendees have checked in yet. At least one verified check-in is required before
              running a draw.
            </Alert>
          </div>
        ) : null}
      </Card>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionStatus ? (
        <Alert tone="success" title="Lucky draw update">
          {actionStatus}
        </Alert>
      ) : null}

      {/* Prize categories */}
      <section aria-labelledby="lucky-draw-prizes-heading" className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <h3 id="lucky-draw-prizes-heading" className="m-0 text-base font-semibold text-text-strong">
            Prize categories ({overview.prizes.length})
          </h3>
          <div className="ui-flex flex-wrap ui-items-center ui-gap-2">
            <Button
              size="sm"
              variant="secondary"
              disabled={savingPrize}
              onClick={() => void handleQuickPreset(1)}
            >
              1 Winner
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={savingPrize}
              onClick={() => void handleQuickPreset(3)}
            >
              3 Winners
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={savingPrize}
              onClick={() => void handleQuickPreset(5)}
            >
              5 Winners
            </Button>
            <Button
              size="sm"
              onClick={() => {
                setEditingPrize(null);
                setPrizeModalError(null);
                setPrizeModalOpen(true);
              }}
            >
              <Plus className="size-4" aria-hidden="true" />
              Add prize
            </Button>
          </div>
        </div>

        {overview.prizes.length === 0 ? (
          <EmptyState
            title="No prize categories yet"
            description="Create a prize category or use a quick-create preset (1, 3, or 5 winners) to start drawing."
          />
        ) : (
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            {overview.prizes.map((prize) => {
              const totalWinnersForPrize = winnerCountByPrize.get(prize.id) ?? 0;
              const maxSelectableCount = Math.max(1, Math.min(10, prize.remaining_slots));
              const selectedCount = Math.min(
                drawCountByPrize[prize.id] ?? 1,
                maxSelectableCount,
              );
              const canDraw =
                drawEligibleStatus &&
                overview.checked_in_count > 0 &&
                prize.remaining_slots > 0 &&
                prize.eligible_count > 0;

              return (
                <Card key={prize.id} compact>
                  <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="ui-flex ui-items-center ui-gap-2">
                        <Gift className="size-4 shrink-0 text-text-muted" aria-hidden="true" />
                        <h4 className="m-0 wrap-anywhere text-base font-semibold text-text-strong">
                          {prize.title}
                        </h4>
                      </div>
                      {prize.description ? (
                        <p className="mt-1 mb-0 wrap-anywhere text-sm text-text-muted">
                          {prize.description}
                        </p>
                      ) : null}
                    </div>
                    <div className="ui-flex shrink-0 ui-items-center ui-gap-1">
                      <Button
                        size="sm"
                        variant="secondary"
                        aria-label={`Edit ${prize.title}`}
                        onClick={() => {
                          setEditingPrize(prize);
                          setPrizeModalError(null);
                          setPrizeModalOpen(true);
                        }}
                      >
                        <Pencil className="size-4" aria-hidden="true" />
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        aria-label={`Archive ${prize.title}`}
                        disabled={totalWinnersForPrize > 0}
                        onClick={() => setArchivingPrize(prize)}
                      >
                        <Trash2 className="size-4" aria-hidden="true" />
                      </Button>
                    </div>
                  </div>

                  <div className="mt-3 ui-flex flex-wrap ui-gap-2">
                    <Badge tone={prize.remaining_slots > 0 ? 'ink' : 'neutral'}>
                      Remaining: {prize.remaining_slots} / {prize.quantity}
                    </Badge>
                    <Badge tone="outline">Eligible pool: {prize.eligible_count}</Badge>
                    {prize.exclude_staff ? <Badge tone="neutral">No staff</Badge> : null}
                    {prize.exclude_speakers ? <Badge tone="neutral">No speakers</Badge> : null}
                    {prize.exclude_prior_event_winners ? (
                      <Badge tone="neutral">Unique winners</Badge>
                    ) : null}
                  </div>

                  <div className="mt-4 ui-flex flex-wrap ui-items-center ui-justify-between ui-gap-2 border-t border-solid border-border-hairline pt-3">
                    {prize.remaining_slots > 1 ? (
                      <div className="ui-flex ui-items-center ui-gap-2">
                        <Label htmlFor={`draw-count-${prize.id}`}>Draw count</Label>
                        <NativeSelect
                          id={`draw-count-${prize.id}`}
                          className="w-20"
                          value={String(selectedCount)}
                          onChange={(e) => {
                            const val = Number.parseInt(e.target.value, 10);
                            setDrawCountByPrize((prev) => ({
                              ...prev,
                              [prize.id]: Number.isFinite(val) ? val : 1,
                            }));
                          }}
                        >
                          {Array.from({ length: maxSelectableCount }, (_, idx) => idx + 1).map(
                            (n) => (
                              <option key={n} value={String(n)}>
                                {n}
                              </option>
                            ),
                          )}
                        </NativeSelect>
                      </div>
                    ) : (
                      <span className="text-xs text-text-subtle">
                        {prize.remaining_slots === 0
                          ? 'Prize slots completed'
                          : 'Draws 1 winner'}
                      </span>
                    )}

                    <Button
                      size="sm"
                      loading={drawingPrizeId === prize.id}
                      disabled={!canDraw || drawingPrizeId !== null}
                      onClick={() => void handleDraw(prize)}
                    >
                      Draw winner
                    </Button>
                  </div>
                </Card>
              );
            })}
          </div>
        )}
      </section>

      {/* Winner history */}
      <section aria-labelledby="lucky-draw-history-heading" className="ui-flex ui-flex-col ui-gap-3">
        <h3 id="lucky-draw-history-heading" className="m-0 text-base font-semibold text-text-strong">
          Winner history ({overview.winners.length})
        </h3>

        {overview.winners.length === 0 ? (
          <EmptyState
            title="No winners drawn yet"
            description="Selected winners, pool sizes, claim timestamps, and absent redraws appear here."
          />
        ) : (
          <Card compact className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-sm">
              <thead>
                <tr className="border-b border-solid border-border-hairline text-xs text-text-subtle">
                  <th scope="col" className="py-2 pr-3 font-medium">
                    Round
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    Prize
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    Winner
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    Pool
                  </th>
                  <th scope="col" className="py-2 pr-3 font-medium">
                    Status
                  </th>
                  <th scope="col" className="py-2 font-medium text-right">
                    Actions
                  </th>
                </tr>
              </thead>
              <tbody>
                {overview.winners.map((winner) => (
                  <tr
                    key={winner.winner_pid}
                    className="border-b border-solid border-border-hairline last:border-b-0"
                  >
                    <td className="py-3 pr-3 whitespace-nowrap font-mono text-xs text-text-muted">
                      #{winner.round_number}
                      {winner.slot_index > 0 ? `.${winner.slot_index + 1}` : ''}
                    </td>
                    <td className="py-3 pr-3 font-medium text-text-strong">{winner.prize_title}</td>
                    <td className="py-3 pr-3">
                      <div className="font-medium text-text-strong">{winner.display_name}</div>
                      <div className="font-mono text-xs text-text-subtle">
                        Ticket …{winner.ticket_suffix} · {formatLuckyDrawTime(winner.drawn_at)}
                      </div>
                      {winner.forfeit_reason ? (
                        <div className="mt-0.5 text-xs text-text-muted">
                          Note: {winner.forfeit_reason}
                        </div>
                      ) : null}
                    </td>
                    <td className="py-3 pr-3 whitespace-nowrap text-text-muted">
                      {winner.eligible_pool_size}
                    </td>
                    <td className="py-3 pr-3 whitespace-nowrap">
                      <StatusPill tone={winnerStatusTone(winner.status)}>
                        {winnerStatusLabel(winner.status)}
                      </StatusPill>
                    </td>
                    <td className="py-3 text-right">
                      {winner.status === 'won' ? (
                        <div className="ui-inline-flex flex-wrap justify-end ui-gap-2">
                          <Button
                            size="sm"
                            variant="outline"
                            loading={claimingWinnerId === winner.winner_pid}
                            onClick={() => void handleClaim(winner)}
                          >
                            <CheckCircle2 className="size-4" aria-hidden="true" />
                            Mark claimed
                          </Button>
                          <Button
                            size="sm"
                            variant="destructive-outline"
                            onClick={() => {
                              setForfeitError(null);
                              setForfeitTarget(winner);
                            }}
                          >
                            <RotateCcw className="size-4" aria-hidden="true" />
                            Absent & redraw
                          </Button>
                        </div>
                      ) : (
                        <span className="text-xs text-text-subtle">
                          {winner.claimed_at
                            ? `Claimed ${formatLuckyDrawTime(winner.claimed_at)}`
                            : winner.forfeited_at
                              ? `Absent ${formatLuckyDrawTime(winner.forfeited_at)}`
                              : 'Recorded'}
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Card>
        )}
      </section>

      <PrizeFormModal
        open={prizeModalOpen}
        editingPrize={editingPrize}
        busy={savingPrize}
        error={prizeModalError}
        onClose={() => {
          setPrizeModalOpen(false);
          setEditingPrize(null);
        }}
        onSubmit={handleSavePrize}
      />

      <ForfeitWinnerModal
        winner={forfeitTarget}
        busy={forfeitBusy}
        error={forfeitError}
        onClose={() => setForfeitTarget(null)}
        onSubmit={handleForfeitSubmit}
      />

      <ConfirmDialog
        open={Boolean(archivingPrize)}
        title="Archive prize category"
        description={
          archivingPrize
            ? `Archive "${archivingPrize.title}"? Archived prizes are hidden from the giveaway stage.`
            : ''
        }
        confirmLabel="Archive prize"
        destructive
        busy={archiveBusy}
        onConfirm={() => void handleArchiveConfirm()}
        onCancel={() => setArchivingPrize(null)}
      />
    </div>
  );
}
