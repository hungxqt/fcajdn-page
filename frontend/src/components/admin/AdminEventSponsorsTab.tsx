import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import {
  ArrowDown,
  ArrowUp,
  ExternalLink,
  Eye,
  EyeOff,
  Pencil,
  Plus,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '@/hooks/useEventStream';
import { SponsorLogoImage } from '@/components/sponsors/SponsorLogoImage';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge, Card } from '@/components/ui/Card';
import { ConfirmDialog } from '@/components/ui/ConfirmDialog';
import { EmptyState, LoadingState } from '@/components/ui/Feedback';
import { SelectField, TextInput } from '@/components/ui/FormFields';
import { Label } from '@/components/ui/Label';
import { Modal } from '@/components/ui/Modal';
import { extractFieldErrors } from '@/lib/errors';
import {
  EVENT_SPONSOR_TIERS,
  EVENT_SPONSOR_TIER_META,
  getSponsorFriendlyErrorMessage,
} from '@/lib/sponsors';
import {
  attachAdminEventSponsor,
  detachAdminEventSponsor,
  listAdminEventSponsors,
  listAdminSponsors,
  reorderAdminEventSponsors,
  updateAdminEventSponsor,
} from '@/lib/sponsorsApi';
import { countChars, toSafeHttpsHref, validateOptionalHttpsUrl } from '@/lib/validation';
import type {
  AdminEventSponsorView,
  AdminEventView,
  AdminSponsorView,
  EventSponsorTier,
} from '@/types/api';

export interface AdminEventSponsorsTabProps {
  event: AdminEventView;
  isGlobalAdmin: boolean;
}

function sortAttachmentsForAdmin(
  items: readonly AdminEventSponsorView[],
): AdminEventSponsorView[] {
  return [...items].sort((a, b) => {
    const tierDiff =
      EVENT_SPONSOR_TIERS.indexOf(a.tier) - EVENT_SPONSOR_TIERS.indexOf(b.tier);
    if (tierDiff !== 0) return tierDiff;
    if (a.display_order !== b.display_order) return a.display_order - b.display_order;
    return a.sponsor.name.localeCompare(b.sponsor.name);
  });
}

export function AdminEventSponsorsTab({
  event,
  isGlobalAdmin,
}: AdminEventSponsorsTabProps) {
  const attachFormId = useId();
  const editFormId = useId();

  const [attachments, setAttachments] = useState<AdminEventSponsorView[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [liveStatusAnnouncement, setLiveStatusAnnouncement] = useState('');

  // Attach sponsor modal
  const [attachOpen, setAttachOpen] = useState(false);
  const [catalogOptions, setCatalogOptions] = useState<AdminSponsorView[]>([]);
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [catalogSearch, setCatalogSearch] = useState('');
  const [selectedSponsorId, setSelectedSponsorId] = useState('');
  const [attachTier, setAttachTier] = useState<EventSponsorTier>('gold');
  const [attachVisible, setAttachVisible] = useState(true);
  const [attachNote, setAttachNote] = useState('');
  const [attachOverrideLabel, setAttachOverrideLabel] = useState('');
  const [attachOverrideUrl, setAttachOverrideUrl] = useState('');
  const [attachErrors, setAttachErrors] = useState<Record<string, string>>({});
  const [attachFormError, setAttachFormError] = useState<string | null>(null);
  const [attaching, setAttaching] = useState(false);

  // Edit attachment modal
  const [editingAttachment, setEditingAttachment] =
    useState<AdminEventSponsorView | null>(null);
  const [editTier, setEditTier] = useState<EventSponsorTier>('gold');
  const [editVisible, setEditVisible] = useState(true);
  const [editNote, setEditNote] = useState('');
  const [editOverrideLabel, setEditOverrideLabel] = useState('');
  const [editOverrideUrl, setEditOverrideUrl] = useState('');
  const [editErrors, setEditErrors] = useState<Record<string, string>>({});
  const [editFormError, setEditFormError] = useState<string | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);

  // Detach & reorder state
  const [detachTarget, setDetachTarget] = useState<AdminEventSponsorView | null>(null);
  const [detaching, setDetaching] = useState(false);
  const [reordering, setReordering] = useState(false);
  const [togglingId, setTogglingId] = useState<string | null>(null);

  const isCancelled = event.status === 'cancelled';
  const hasLoadedRef = useRef(false);

  const loadAttachments = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      const skipSpinner = silent && hasLoadedRef.current;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await listAdminEventSponsors(event.id, signal);
        if (!signal?.aborted) {
          setAttachments(sortAttachmentsForAdmin(res));
          setLoadError(null);
          hasLoadedRef.current = true;
        }
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'AbortError') && !signal?.aborted && !skipSpinner) {
          setLoadError(getSponsorFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [event.id],
  );

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAttachments(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAttachments]);

  useEventStream({
    module: 'realtime.community',
    topics: [`event:${event.id}:sponsors`],
    onEvent: () => void loadAttachments(undefined, true),
    onResync: () => void loadAttachments(undefined, true),
  });

  const loadCatalogChoices = useCallback(async (q: string) => {
    setCatalogLoading(true);
    try {
      const res = await listAdminSponsors({
        status: 'active',
        q: q.trim() || undefined,
        page: 1,
        page_size: 50,
      });
      setCatalogOptions(res.data);
    } catch (err) {
      setAttachFormError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setCatalogLoading(false);
    }
  }, []);

  const openAttachModal = () => {
    setCatalogSearch('');
    setSelectedSponsorId('');
    setAttachTier('gold');
    setAttachVisible(true);
    setAttachNote('');
    setAttachOverrideLabel('');
    setAttachOverrideUrl('');
    setAttachErrors({});
    setAttachFormError(null);
    setAttachOpen(true);
    void loadCatalogChoices('');
  };

  const openEditModal = (item: AdminEventSponsorView) => {
    setEditingAttachment(item);
    setEditTier(item.tier);
    setEditVisible(item.is_visible);
    setEditNote(item.custom_note ?? '');
    setEditOverrideLabel(item.override_promo_label ?? '');
    setEditOverrideUrl(item.override_promo_url ?? '');
    setEditErrors({});
    setEditFormError(null);
  };

  const validateAttachmentFields = (values: {
    sponsorId?: string;
    requireSponsor?: boolean;
    note: string;
    overrideLabel: string;
    overrideUrl: string;
  }): Record<string, string> => {
    const errs: Record<string, string> = {};
    if (values.requireSponsor && !values.sponsorId) {
      errs.sponsor_id = 'Select an active catalog sponsor to attach.';
    }
    if (values.note.includes('\0') || /[\r\n]/.test(values.note)) {
      errs.custom_note = 'Custom note must be a single line without line breaks.';
    } else if (countChars(values.note.trim()) > 240) {
      errs.custom_note = 'Custom note must be no more than 240 characters.';
    }
    const label = values.overrideLabel.trim();
    const url = values.overrideUrl.trim();
    if (label || url) {
      if (!label) {
        errs.override_promo_label = 'Enter a promo label when setting an override promo URL.';
      } else if (values.overrideLabel.includes('\0') || /[\r\n]/.test(values.overrideLabel)) {
        errs.override_promo_label = 'Promo label must be a single line.';
      } else if (countChars(label) < 2 || countChars(label) > 60) {
        errs.override_promo_label = 'Promo label must be between 2 and 60 characters.';
      }
      if (!url) {
        errs.override_promo_url = 'Enter an https:// URL when setting an override promo label.';
      } else {
        const urlErr = validateOptionalHttpsUrl(url, 'Override promo URL', 500);
        if (urlErr) errs.override_promo_url = urlErr;
      }
    }
    return errs;
  };

  const handleAttachSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (attaching || isCancelled) return;
    setAttachFormError(null);

    const errs = validateAttachmentFields({
      sponsorId: selectedSponsorId,
      requireSponsor: true,
      note: attachNote,
      overrideLabel: attachOverrideLabel,
      overrideUrl: attachOverrideUrl,
    });
    setAttachErrors(errs);
    if (Object.keys(errs).length > 0) return;

    const sameTierCount = attachments.filter((a) => a.tier === attachTier).length;
    setAttaching(true);
    try {
      const created = await attachAdminEventSponsor(event.id, {
        sponsor_id: selectedSponsorId,
        tier: attachTier,
        display_order: sameTierCount,
        is_visible: attachVisible,
        custom_note: attachNote.trim() || undefined,
        override_promo_label: attachOverrideLabel.trim() || undefined,
        override_promo_url: attachOverrideUrl.trim() || undefined,
      });
      setAttachments((prev) => sortAttachmentsForAdmin([...prev, created]));
      setActionSuccess(`Attached "${created.sponsor.name}" under ${EVENT_SPONSOR_TIER_META[created.tier].label}.`);
      setAttachOpen(false);
    } catch (err) {
      const apiFields = extractFieldErrors(err);
      if (Object.keys(apiFields).length > 0) setAttachErrors(apiFields);
      setAttachFormError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setAttaching(false);
    }
  };

  const handleEditSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editingAttachment || savingEdit || isCancelled) return;
    setEditFormError(null);

    const errs = validateAttachmentFields({
      note: editNote,
      overrideLabel: editOverrideLabel,
      overrideUrl: editOverrideUrl,
    });
    setEditErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingEdit(true);
    try {
      const updated = await updateAdminEventSponsor(event.id, editingAttachment.id, {
        tier: editTier,
        is_visible: editVisible,
        custom_note: editNote.trim() || null,
        override_promo_label: editOverrideLabel.trim() || null,
        override_promo_url: editOverrideUrl.trim() || null,
      });
      setAttachments((prev) =>
        sortAttachmentsForAdmin(
          prev.map((item) => (item.id === updated.id ? updated : item)),
        ),
      );
      setActionSuccess(`Updated "${updated.sponsor.name}" settings for this event.`);
      setEditingAttachment(null);
    } catch (err) {
      const apiFields = extractFieldErrors(err);
      if (Object.keys(apiFields).length > 0) setEditErrors(apiFields);
      setEditFormError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setSavingEdit(false);
    }
  };

  const handleToggleVisibility = async (item: AdminEventSponsorView) => {
    if (togglingId || isCancelled) return;
    setActionError(null);
    setTogglingId(item.id);
    try {
      const updated = await updateAdminEventSponsor(event.id, item.id, {
        is_visible: !item.is_visible,
      });
      setAttachments((prev) =>
        sortAttachmentsForAdmin(
          prev.map((row) => (row.id === updated.id ? updated : row)),
        ),
      );
      setLiveStatusAnnouncement(
        `${updated.sponsor.name} is now ${updated.is_visible ? 'visible' : 'hidden'} on this event.`,
      );
    } catch (err) {
      setActionError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setTogglingId(null);
    }
  };

  const handleMoveInTier = async (item: AdminEventSponsorView, direction: -1 | 1) => {
    if (reordering || isCancelled) return;
    const sameTier = attachments.filter((row) => row.tier === item.tier);
    const idx = sameTier.findIndex((row) => row.id === item.id);
    const targetIdx = idx + direction;
    if (idx < 0 || targetIdx < 0 || targetIdx >= sameTier.length) return;

    const reorderedTier = [...sameTier];
    const [moved] = reorderedTier.splice(idx, 1);
    reorderedTier.splice(targetIdx, 0, moved);

    setReordering(true);
    setActionError(null);
    try {
      const updatedList = await reorderAdminEventSponsors(event.id, {
        items: reorderedTier.map((row, orderIdx) => ({
          attachment_id: row.id,
          display_order: orderIdx,
        })),
      });
      setAttachments(sortAttachmentsForAdmin(updatedList));
      setLiveStatusAnnouncement(
        `Moved ${item.sponsor.name} ${direction === -1 ? 'up' : 'down'} in ${EVENT_SPONSOR_TIER_META[item.tier].groupTitle}.`,
      );
    } catch (err) {
      setActionError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setReordering(false);
    }
  };

  const handleConfirmDetach = async () => {
    if (!detachTarget || detaching || isCancelled) return;
    setDetaching(true);
    setActionError(null);
    try {
      await detachAdminEventSponsor(event.id, detachTarget.id);
      setAttachments((prev) => prev.filter((row) => row.id !== detachTarget.id));
      setActionSuccess(`Detached "${detachTarget.sponsor.name}" from this event.`);
      setDetachTarget(null);
    } catch (err) {
      setActionError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setDetaching(false);
    }
  };

  const attachedSponsorIds = new Set(attachments.map((item) => item.sponsor.id));

  return (
    <div className="ui-flex ui-flex-col ui-gap-5" data-slot="admin-event-sponsors-tab">
      <p className="sr-only" role="status" aria-live="polite">
        {liveStatusAnnouncement}
      </p>

      {isCancelled ? (
        <Alert tone="warning">
          This event is cancelled. Event sponsors are read-only and hidden from public listings.
        </Alert>
      ) : null}

      {!isGlobalAdmin ? (
        <Alert tone="info">
          You are managing sponsors for this event as an assigned co-organizer. Platform admins manage
          the global sponsor catalog and logo uploads.
        </Alert>
      ) : null}

      {actionSuccess ? (
        <Alert
          tone="success"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => setActionSuccess(null)}>
              Dismiss
            </Button>
          }
        >
          {actionSuccess}
        </Alert>
      ) : null}
      {actionError ? (
        <Alert
          tone="destructive"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => setActionError(null)}>
              Dismiss
            </Button>
          }
        >
          {actionError}
        </Alert>
      ) : null}
      {loadError ? (
        <Alert tone="destructive">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
            <span>{loadError}</span>
            <Button type="button" size="sm" variant="outline" onClick={() => void loadAttachments()}>
              Retry
            </Button>
          </div>
        </Alert>
      ) : null}

      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <div>
          <h2 className="ui-m-0 text-lg font-semibold text-text-strong">
            Event Sponsors ({attachments.length})
          </h2>
          <p className="ui-m-0 ui-text-sm text-text-muted">
            Assign sponsors by tier, adjust display order within each tier, or toggle public visibility.
          </p>
        </div>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          {isGlobalAdmin ? (
            <Button asChild variant="outline" size="sm">
              <Link to="/admin/sponsors">Open sponsor catalog</Link>
            </Button>
          ) : null}
          <Button type="button" disabled={isCancelled || loading} onClick={openAttachModal}>
            <Plus size={16} aria-hidden="true" />
            Attach sponsor
          </Button>
        </div>
      </div>

      {loading ? (
        <LoadingState label="Loading event sponsors..." />
      ) : attachments.length === 0 ? (
        <EmptyState
          title="No sponsors attached yet"
          description="Attach active sponsors from the catalog to showcase them on this event page, recap band, and follow-up emails."
          action={
            <Button type="button" disabled={isCancelled} onClick={openAttachModal}>
              <Plus size={16} aria-hidden="true" />
              Attach first sponsor
            </Button>
          }
        />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-4">
          {EVENT_SPONSOR_TIERS.map((tier) => {
            const groupItems = attachments.filter((item) => item.tier === tier);
            if (groupItems.length === 0) return null;
            const tierMeta = EVENT_SPONSOR_TIER_META[tier];

            return (
              <Card key={tier} compact className="ui-flex ui-flex-col ui-gap-3">
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                  <h3 className="ui-m-0 text-base font-semibold text-text-strong">
                    {tierMeta.groupTitle}
                  </h3>
                  <Badge tone={tierMeta.badgeTone}>{groupItems.length}</Badge>
                </div>

                <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0">
                  {groupItems.map((item, idx) => {
                    const safeWebsite = toSafeHttpsHref(item.sponsor.website_url);
                    const safePromo = toSafeHttpsHref(item.promo_url);
                    const isFirst = idx === 0;
                    const isLast = idx + 1 >= groupItems.length;

                    return (
                      <li
                        key={item.id}
                        className="ui-flex ui-flex-col ui-gap-3 py-3 first:pt-0 last:pb-0 md:flex-row md:items-center md:justify-between"
                      >
                        <div className="ui-flex min-w-0 ui-items-start ui-gap-3">
                          <SponsorLogoImage
                            name={item.sponsor.name}
                            logoUrl={item.sponsor.logo_url}
                            logoWidth={item.sponsor.logo_width}
                            logoHeight={item.sponsor.logo_height}
                            size="sm"
                          />
                          <div className="min-w-0 ui-flex ui-flex-col ui-gap-1">
                            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                              <span className="font-semibold text-text-strong wrap-anywhere">
                                {item.sponsor.name}
                              </span>
                              {!item.is_visible ? (
                                <Badge tone="neutral">Hidden</Badge>
                              ) : null}
                              {item.sponsor_status === 'archived' ? (
                                <Badge tone="destructive">Catalog archived</Badge>
                              ) : null}
                            </div>

                            {item.custom_note ? (
                              <span className="ui-text-xs text-text-default wrap-anywhere">
                                {item.custom_note}
                              </span>
                            ) : null}

                            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 text-xs text-text-muted">
                              {safeWebsite ? (
                                <a
                                  href={safeWebsite}
                                  target="_blank"
                                  rel="noopener noreferrer"
                                  className="ui-inline-flex ui-items-center ui-gap-1 text-text-strong underline underline-offset-4"
                                >
                                  <ExternalLink size={12} aria-hidden="true" />
                                  Website
                                </a>
                              ) : null}
                              {safePromo ? (
                                <span className="ui-inline-flex ui-items-center ui-gap-1">
                                  <Sparkles size={12} aria-hidden="true" />
                                  {item.promo_label || 'Promo link'}
                                </span>
                              ) : null}
                            </div>
                          </div>
                        </div>

                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1.5 shrink-0">
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="min-h-[44px] min-w-[44px] px-2.5"
                            disabled={isCancelled || isFirst || reordering}
                            aria-label={`Move ${item.sponsor.name} up`}
                            onClick={() => void handleMoveInTier(item, -1)}
                          >
                            <ArrowUp size={15} aria-hidden="true" />
                          </Button>
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="min-h-[44px] min-w-[44px] px-2.5"
                            disabled={isCancelled || isLast || reordering}
                            aria-label={`Move ${item.sponsor.name} down`}
                            onClick={() => void handleMoveInTier(item, 1)}
                          >
                            <ArrowDown size={15} aria-hidden="true" />
                          </Button>
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="min-h-[44px] min-w-[44px]"
                            disabled={isCancelled || togglingId === item.id}
                            aria-pressed={item.is_visible}
                            aria-label={
                              item.is_visible
                                ? `Hide ${item.sponsor.name} from public view`
                                : `Show ${item.sponsor.name} in public view`
                            }
                            onClick={() => void handleToggleVisibility(item)}
                          >
                            {item.is_visible ? (
                              <>
                                <Eye size={14} aria-hidden="true" />
                                Visible
                              </>
                            ) : (
                              <>
                                <EyeOff size={14} aria-hidden="true" />
                                Hidden
                              </>
                            )}
                          </Button>
                          <Button
                            type="button"
                            size="sm"
                            variant="outline"
                            className="min-h-[44px] min-w-[44px]"
                            disabled={isCancelled}
                            onClick={() => openEditModal(item)}
                          >
                            <Pencil size={14} aria-hidden="true" />
                            Edit
                          </Button>
                          <Button
                            type="button"
                            size="sm"
                            variant="destructive-outline"
                            className="min-h-[44px] min-w-[44px] px-2.5"
                            disabled={isCancelled}
                            aria-label={`Detach ${item.sponsor.name}`}
                            onClick={() => setDetachTarget(item)}
                          >
                            <Trash2 size={15} aria-hidden="true" />
                          </Button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              </Card>
            );
          })}
        </div>
      )}

      {/* Attach sponsor modal */}
      <Modal
        open={attachOpen}
        size="md"
        title="Attach sponsor to event"
        onClose={() => {
          if (!attaching) setAttachOpen(false);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={attaching}
              onClick={() => setAttachOpen(false)}
            >
              Cancel
            </Button>
            <Button type="submit" form={attachFormId} loading={attaching}>
              Attach sponsor
            </Button>
          </>
        }
      >
        <form id={attachFormId} onSubmit={handleAttachSubmit} className="form-stack" noValidate>
          {attachFormError ? <Alert tone="destructive">{attachFormError}</Alert> : null}

          <div className="ui-flex ui-flex-col ui-gap-2">
            <TextInput
              id={`${attachFormId}-search`}
              type="search"
              label="Filter active catalog sponsors"
              placeholder="Search catalog by name..."
              value={catalogSearch}
              onChange={(e) => {
                const next = e.target.value;
                setCatalogSearch(next);
                void loadCatalogChoices(next);
              }}
            />

            <SelectField
              id={`${attachFormId}-sponsor`}
              name="sponsor_id"
              label="Catalog sponsor"
              required
              disabled={catalogLoading}
              value={selectedSponsorId}
              error={attachErrors.sponsor_id}
              onChange={(e) => {
                setSelectedSponsorId(e.target.value);
                if (attachErrors.sponsor_id) {
                  setAttachErrors((prev) => ({ ...prev, sponsor_id: '' }));
                }
              }}
            >
              <option value="">
                {catalogLoading ? 'Loading active sponsors...' : 'Select a sponsor'}
              </option>
              {catalogOptions.map((option) => {
                const alreadyAttached = attachedSponsorIds.has(option.id);
                return (
                  <option
                    key={option.id}
                    value={option.id}
                    disabled={alreadyAttached}
                  >
                    {option.name}
                    {alreadyAttached ? ' (Already attached)' : ''}
                  </option>
                );
              })}
            </SelectField>
          </div>

          <SelectField
            id={`${attachFormId}-tier`}
            name="tier"
            label="Sponsorship tier"
            required
            value={attachTier}
            onChange={(e) => setAttachTier(e.target.value as EventSponsorTier)}
          >
            {EVENT_SPONSOR_TIERS.map((tier) => (
              <option key={tier} value={tier}>
                {EVENT_SPONSOR_TIER_META[tier].label}
              </option>
            ))}
          </SelectField>

          <TextInput
            id={`${attachFormId}-note`}
            name="custom_note"
            label="Event recognition note (optional)"
            placeholder="e.g. Provided cloud lab credits & lunch"
            maxLength={240}
            value={attachNote}
            error={attachErrors.custom_note}
            onChange={(e) => setAttachNote(e.target.value)}
          />

          <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
            <TextInput
              id={`${attachFormId}-promo-label`}
              name="override_promo_label"
              label="Event promo label override (optional)"
              maxLength={60}
              value={attachOverrideLabel}
              error={attachErrors.override_promo_label}
              onChange={(e) => setAttachOverrideLabel(e.target.value)}
            />
            <TextInput
              id={`${attachFormId}-promo-url`}
              name="override_promo_url"
              type="url"
              label="Event promo URL override (optional)"
              placeholder="https://example.com/event-perk"
              maxLength={500}
              value={attachOverrideUrl}
              error={attachErrors.override_promo_url}
              onChange={(e) => setAttachOverrideUrl(e.target.value)}
            />
          </div>

          <div className="ui-flex ui-items-center ui-gap-2.5">
            <input
              id={`${attachFormId}-visible`}
              type="checkbox"
              checked={attachVisible}
              onChange={(e) => setAttachVisible(e.target.checked)}
              className="size-5 shrink-0 cursor-pointer accent-action-primary"
            />
            <Label htmlFor={`${attachFormId}-visible`}>
              Show on public event page and follow-up emails
            </Label>
          </div>
        </form>
      </Modal>

      {/* Edit attachment modal */}
      <Modal
        open={editingAttachment !== null}
        size="md"
        title={
          editingAttachment
            ? `Edit attachment: ${editingAttachment.sponsor.name}`
            : 'Edit event sponsor'
        }
        onClose={() => {
          if (!savingEdit) setEditingAttachment(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={savingEdit}
              onClick={() => setEditingAttachment(null)}
            >
              Cancel
            </Button>
            <Button type="submit" form={editFormId} loading={savingEdit}>
              Save changes
            </Button>
          </>
        }
      >
        <form id={editFormId} onSubmit={handleEditSubmit} className="form-stack" noValidate>
          {editFormError ? <Alert tone="destructive">{editFormError}</Alert> : null}

          <SelectField
            id={`${editFormId}-tier`}
            name="tier"
            label="Sponsorship tier"
            required
            value={editTier}
            onChange={(e) => setEditTier(e.target.value as EventSponsorTier)}
          >
            {EVENT_SPONSOR_TIERS.map((tier) => (
              <option key={tier} value={tier}>
                {EVENT_SPONSOR_TIER_META[tier].label}
              </option>
            ))}
          </SelectField>

          <TextInput
            id={`${editFormId}-note`}
            name="custom_note"
            label="Event recognition note (optional)"
            maxLength={240}
            value={editNote}
            error={editErrors.custom_note}
            onChange={(e) => setEditNote(e.target.value)}
          />

          <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
            <TextInput
              id={`${editFormId}-promo-label`}
              name="override_promo_label"
              label="Event promo label override (optional)"
              maxLength={60}
              value={editOverrideLabel}
              error={editErrors.override_promo_label}
              onChange={(e) => setEditOverrideLabel(e.target.value)}
            />
            <TextInput
              id={`${editFormId}-promo-url`}
              name="override_promo_url"
              type="url"
              label="Event promo URL override (optional)"
              placeholder="https://example.com/event-perk"
              maxLength={500}
              value={editOverrideUrl}
              error={editErrors.override_promo_url}
              onChange={(e) => setEditOverrideUrl(e.target.value)}
            />
          </div>

          <div className="ui-flex ui-items-center ui-gap-2.5">
            <input
              id={`${editFormId}-visible`}
              type="checkbox"
              checked={editVisible}
              onChange={(e) => setEditVisible(e.target.checked)}
              className="size-5 shrink-0 cursor-pointer accent-action-primary"
            />
            <Label htmlFor={`${editFormId}-visible`}>
              Show on public event page and follow-up emails
            </Label>
          </div>
        </form>
      </Modal>

      {/* Detach confirmation dialog */}
      <ConfirmDialog
        open={detachTarget !== null}
        destructive
        busy={detaching}
        title={
          detachTarget
            ? `Detach "${detachTarget.sponsor.name}" from this event?`
            : 'Detach sponsor?'
        }
        description="This removes the sponsor from this event only. The sponsor stays intact in the global catalog for other events."
        confirmLabel="Detach sponsor"
        onCancel={() => {
          if (!detaching) setDetachTarget(null);
        }}
        onConfirm={() => void handleConfirmDetach()}
      />
    </div>
  );
}
