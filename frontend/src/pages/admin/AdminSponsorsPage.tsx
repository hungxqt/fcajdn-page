import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ChangeEvent,
  type FormEvent,
} from 'react';
import { useSearchParams } from 'react-router-dom';
import {
  Archive,
  ExternalLink,
  ImagePlus,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Sparkles,
  Trash2,
} from 'lucide-react';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
} from '@/components/admin/AdminPage';
import { SponsorLogoImage } from '@/components/sponsors/SponsorLogoImage';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge, Card } from '@/components/ui/Card';
import { ConfirmDialog } from '@/components/ui/ConfirmDialog';
import { EmptyState, LoadingState } from '@/components/ui/Feedback';
import { SelectField, TextInput, TextareaField } from '@/components/ui/FormFields';
import { Input } from '@/components/ui/Input';
import { Label } from '@/components/ui/Label';
import { Modal } from '@/components/ui/Modal';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { PaginatedList } from '@/components/ui/PaginatedList';
import { StatusPill } from '@/components/ui/StatusPill';
import { extractFieldErrors } from '@/lib/errors';
import { formatFileSize } from '@/lib/format';
import {
  COMMUNITY_PARTNER_TIERS,
  COMMUNITY_PARTNER_TIER_META,
  SPONSOR_LOGO_ACCEPT,
  getSponsorFriendlyErrorMessage,
  validateSponsorLogoFile,
} from '@/lib/sponsors';
import {
  createAdminSponsor,
  deleteSponsorLogo,
  getAdminSponsor,
  listAdminSponsors,
  updateAdminSponsor,
  uploadSponsorLogo,
} from '@/lib/sponsorsApi';
import { useDocumentTitle } from '@/lib/useDocumentTitle';
import { useEventStream } from '@/hooks/useEventStream';
import { countChars, toSafeHttpsHref, validateOptionalHttpsUrl } from '@/lib/validation';
import type {
  AdminSponsorView,
  CommunityPartnerTier,
  CreateSponsorRequest,
  ListResponse,
  UpdateSponsorRequest,
} from '@/types/api';

const PAGE_SIZE = 12;

interface SponsorFormState {
  name: string;
  description: string;
  website_url: string;
  promo_label: string;
  promo_url: string;
  is_community_partner: boolean;
  community_partner_tier: CommunityPartnerTier;
  community_display_order: string;
}

const EMPTY_FORM: SponsorFormState = {
  name: '',
  description: '',
  website_url: '',
  promo_label: '',
  promo_url: '',
  is_community_partner: false,
  community_partner_tier: 'community',
  community_display_order: '0',
};

function formStateFromSponsor(s: AdminSponsorView): SponsorFormState {
  return {
    name: s.name,
    description: s.description ?? '',
    website_url: s.website_url ?? '',
    promo_label: s.promo_label ?? '',
    promo_url: s.promo_url ?? '',
    is_community_partner: s.is_community_partner,
    community_partner_tier: s.community_partner_tier ?? 'community',
    community_display_order: String(s.community_display_order ?? 0),
  };
}

export function AdminSponsorsPage() {
  useDocumentTitle('Sponsors & partners');

  const searchInputId = useId();
  const statusSelectId = useId();
  const partnerSelectId = useId();
  const modalFormId = useId();
  const logoFileId = useId();
  const logoFileInputRef = useRef<HTMLInputElement | null>(null);
  const headingRef = useRef<HTMLHeadingElement | null>(null);

  const [searchParams, setSearchParams] = useSearchParams();
  const query = searchParams.get('q')?.trim() ?? '';
  const rawStatus = searchParams.get('status');
  const statusFilter = rawStatus === 'active' || rawStatus === 'archived' ? rawStatus : 'all';
  const rawPartner = searchParams.get('partner');
  const partnerFilter = rawPartner === 'partners' || rawPartner === 'event_only' ? rawPartner : 'all';
  const rawPage = Number(searchParams.get('page'));
  const page = Number.isSafeInteger(rawPage) && rawPage >= 1 ? rawPage : 1;
  const filterCount = Number(Boolean(query)) + Number(statusFilter !== 'all') + Number(partnerFilter !== 'all');
  const filterKey = JSON.stringify([query, statusFilter, partnerFilter]);
  const requestKey = JSON.stringify([filterKey, page]);

  const [draft, setDraft] = useState({ source: query, value: query });
  if (draft.source !== query) setDraft({ source: query, value: query });
  const queryText = draft.source === query ? draft.value : query;
  const setQueryText = (value: string) => setDraft({ source: query, value });

  const updateParam = useCallback((key: string, value: string, replace = false) => {
    const next = new URLSearchParams(searchParams);
    if (key !== 'page') next.delete('page');
    if (value) next.set(key, value);
    else next.delete(key);
    if (next.toString() !== searchParams.toString()) setSearchParams(next, { replace });
  }, [searchParams, setSearchParams]);
  const setPage = (value: number) => updateParam('page', value > 1 ? String(value) : '');
  const searchTerm = queryText.trim();
  const applySearch = () => {
    if (searchTerm !== query) updateParam('q', searchTerm);
  };
  const clearFilters = () => {
    setQueryText('');
    const next = new URLSearchParams(searchParams);
    for (const key of ['q', 'status', 'partner', 'page']) next.delete(key);
    setSearchParams(next);
  };
  useEffect(() => {
    if (searchTerm === query) return;
    const timer = window.setTimeout(() => updateParam('q', searchTerm), 300);
    return () => window.clearTimeout(timer);
  }, [query, searchTerm, updateParam]);

  const [storedCatalog, setCatalog] = useState<ListResponse<AdminSponsorView> | null>(null);
  const [loadedKeys, setLoadedKeys] = useState<{ requestKey: string; filterKey: string } | null>(null);
  const catalog = loadedKeys?.requestKey === requestKey ? storedCatalog : null;
  const paginationMeta = catalog?.meta ?? (
    storedCatalog && loadedKeys?.filterKey === filterKey ? { ...storedCatalog.meta, page } : undefined
  );
  const [loading, setLoading] = useState(true);
  const [failure, setFailure] = useState<{ key: string; message: string } | null>(null);
  const loadError = failure?.key === requestKey ? failure.message : null;
  const [refreshKey, setRefreshKey] = useState(0);
  const retryCatalog = () => setRefreshKey((key) => key + 1);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);

  // Create / Edit catalog modal state
  const [formOpen, setFormOpen] = useState(false);
  const [editingSponsor, setEditingSponsor] = useState<AdminSponsorView | null>(null);
  const [formState, setFormState] = useState<SponsorFormState>(EMPTY_FORM);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [savingForm, setSavingForm] = useState(false);

  // Logo management modal state
  const [logoSponsor, setLogoSponsor] = useState<AdminSponsorView | null>(null);
  const [selectedLogoFile, setSelectedLogoFile] = useState<File | null>(null);
  const [logoError, setLogoError] = useState<string | null>(null);
  const [logoConflict, setLogoConflict] = useState(false);
  const [uploadingLogo, setUploadingLogo] = useState(false);
  const [deletingLogo, setDeletingLogo] = useState(false);
  const [reloadingLogoSponsor, setReloadingLogoSponsor] = useState(false);

  // Archive / Restore dialog state
  const [archiveTarget, setArchiveTarget] = useState<AdminSponsorView | null>(null);
  const [archiveBusy, setArchiveBusy] = useState(false);

  const [streamRevision, setStreamRevision] = useState(0);
  const activeCatalogRequest = useRef<AbortController | null>(null);
  const loadedRequest = useRef<string | null>(null);
  const loadKey = JSON.stringify([requestKey, refreshKey]);

  useLayoutEffect(() => {
    const controller = new AbortController();
    activeCatalogRequest.current = controller;
    const { signal } = controller;
    const silent = loadedRequest.current === loadKey;
    if (!silent) loadedRequest.current = null;

    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      if (!silent) {
        setLoading(true);
        setFailure(null);
      }
      try {
        const res = await listAdminSponsors(
          {
            q: query || undefined,
            status: statusFilter,
            community_partner:
              partnerFilter === 'all'
                ? undefined
                : partnerFilter === 'partners',
            page,
            page_size: PAGE_SIZE,
          },
          signal,
        );
        if (signal.aborted) return;
        const lastPage = Math.max(1, res.meta.total_pages);
        if (page > lastPage && res.data.length === 0) {
          updateParam('page', lastPage > 1 ? String(lastPage) : '', true);
          return;
        }
        loadedRequest.current = loadKey;
        setLoadedKeys({ requestKey, filterKey });
        setCatalog(res);
        setFailure(null);
      } catch (err) {
        if (!signal.aborted && !silent && !(err instanceof DOMException && err.name === 'AbortError')) {
          setFailure({ key: requestKey, message: getSponsorFriendlyErrorMessage(err) });
        }
      } finally {
        if (!signal.aborted && !silent) setLoading(false);
        if (activeCatalogRequest.current === controller) activeCatalogRequest.current = null;
      }
    });

    return () => {
      controller.abort();
      if (activeCatalogRequest.current === controller) activeCatalogRequest.current = null;
    };
  }, [query, statusFilter, partnerFilter, page, requestKey, filterKey, updateParam, loadKey, streamRevision]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: 'realtime.community',
    topics: ['public:sponsors'],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
  });

  const upsertCatalogItem = (updated: AdminSponsorView) => {
    if (activeCatalogRequest.current) {
      activeCatalogRequest.current.abort();
      reloadFromStream();
    }
    setCatalog((prev) => {
      if (!prev) return prev;
      const exists = prev.data.some((item) => item.id === updated.id);
      if (!exists) return prev;
      return {
        ...prev,
        data: prev.data.map((item) => (item.id === updated.id ? updated : item)),
      };
    });
  };

  const openCreateModal = () => {
    setEditingSponsor(null);
    setFormState(EMPTY_FORM);
    setFieldErrors({});
    setFormError(null);
    setFormOpen(true);
  };

  const openEditModal = (sponsor: AdminSponsorView) => {
    setEditingSponsor(sponsor);
    setFormState(formStateFromSponsor(sponsor));
    setFieldErrors({});
    setFormError(null);
    setFormOpen(true);
  };

  const openLogoModal = (sponsor: AdminSponsorView) => {
    setLogoSponsor(sponsor);
    setSelectedLogoFile(null);
    setLogoError(null);
    setLogoConflict(false);
    if (logoFileInputRef.current) {
      logoFileInputRef.current.value = '';
    }
  };

  const validateSponsorForm = (): {
    valid: boolean;
    orderNum: number;
  } => {
    const errs: Record<string, string> = {};
    const trimmedName = formState.name.trim();
    if (formState.name.includes('\0') || /[\r\n]/.test(formState.name)) {
      errs.name = 'Name must be a single line without control characters.';
    } else if (countChars(trimmedName) < 2 || countChars(trimmedName) > 120) {
      errs.name = 'Sponsor name must be between 2 and 120 characters.';
    }

    if (formState.description.includes('\0')) {
      errs.description = 'Description contains an invalid character.';
    } else if (countChars(formState.description.trim()) > 600) {
      errs.description = 'Description must be no more than 600 characters.';
    }

    const websiteErr = validateOptionalHttpsUrl(formState.website_url, 'Website URL', 500);
    if (websiteErr) errs.website_url = websiteErr;

    const trimmedPromoUrl = formState.promo_url.trim();
    const trimmedPromoLabel = formState.promo_label.trim();
    if (trimmedPromoUrl || trimmedPromoLabel) {
      if (!trimmedPromoLabel) {
        errs.promo_label = 'Enter a short promo button label when setting a promo URL.';
      } else if (formState.promo_label.includes('\0') || /[\r\n]/.test(formState.promo_label)) {
        errs.promo_label = 'Promo label must be a single line.';
      } else if (countChars(trimmedPromoLabel) < 2 || countChars(trimmedPromoLabel) > 60) {
        errs.promo_label = 'Promo label must be between 2 and 60 characters.';
      }
      if (!trimmedPromoUrl) {
        errs.promo_url = 'Enter an https:// promo URL when setting a promo label.';
      } else {
        const promoUrlErr = validateOptionalHttpsUrl(formState.promo_url, 'Promo URL', 500);
        if (promoUrlErr) errs.promo_url = promoUrlErr;
      }
    }

    let orderNum = 0;
    if (formState.is_community_partner) {
      const parsed = Number(formState.community_display_order.trim() || '0');
      if (!Number.isInteger(parsed) || parsed < 0 || parsed > 10000) {
        errs.community_display_order = 'Display order must be a whole number from 0 to 10,000.';
      } else {
        orderNum = parsed;
      }
    }

    setFieldErrors(errs);
    return { valid: Object.keys(errs).length === 0, orderNum };
  };

  const handleSaveSponsor = async (e: FormEvent) => {
    e.preventDefault();
    if (savingForm) return;
    setFormError(null);
    const { valid, orderNum } = validateSponsorForm();
    if (!valid) return;

    const trimmedName = formState.name.trim();
    const trimmedDesc = formState.description.trim();
    const trimmedWebsite = formState.website_url.trim();
    const trimmedPromoUrl = formState.promo_url.trim();
    const trimmedPromoLabel = formState.promo_label.trim();

    setSavingForm(true);
    try {
      if (editingSponsor) {
        const payload: UpdateSponsorRequest = {
          name: trimmedName,
          description: trimmedDesc || null,
          website_url: trimmedWebsite || null,
          promo_url: trimmedPromoUrl || null,
          promo_label: trimmedPromoLabel || null,
          is_community_partner: formState.is_community_partner,
          community_partner_tier: formState.is_community_partner
            ? formState.community_partner_tier
            : null,
          community_display_order: formState.is_community_partner ? orderNum : 0,
        };
        const updated = await updateAdminSponsor(editingSponsor.id, payload);
        upsertCatalogItem(updated);
        setActionSuccess(`Updated sponsor "${updated.name}".`);
        setFormOpen(false);
        retryCatalog();
      } else {
        const payload: CreateSponsorRequest = {
          name: trimmedName,
          description: trimmedDesc || undefined,
          website_url: trimmedWebsite || undefined,
          promo_url: trimmedPromoUrl || undefined,
          promo_label: trimmedPromoLabel || undefined,
          is_community_partner: formState.is_community_partner,
          community_partner_tier: formState.is_community_partner
            ? formState.community_partner_tier
            : undefined,
          community_display_order: formState.is_community_partner ? orderNum : undefined,
        };
        const created = await createAdminSponsor(payload);
        setActionSuccess(`Added sponsor "${created.name}".`);
        setFormOpen(false);
        setPage(1);
        retryCatalog();
      }
    } catch (err) {
      const apiFields = extractFieldErrors(err);
      if (Object.keys(apiFields).length > 0) {
        setFieldErrors(apiFields);
      }
      setFormError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setSavingForm(false);
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0] ?? null;
    setLogoError(null);
    setLogoConflict(false);
    if (!file) {
      setSelectedLogoFile(null);
      return;
    }
    const clientErr = validateSponsorLogoFile(file);
    if (clientErr) {
      setSelectedLogoFile(null);
      setLogoError(clientErr);
      e.target.value = '';
      return;
    }
    setSelectedLogoFile(file);
  };

  const handleUploadLogo = async (e: FormEvent) => {
    e.preventDefault();
    if (!logoSponsor || !selectedLogoFile || uploadingLogo || deletingLogo) return;
    setLogoError(null);
    setLogoConflict(false);
    setUploadingLogo(true);
    try {
      const updated = await uploadSponsorLogo({
        sponsorId: logoSponsor.id,
        logoVersion: logoSponsor.logo_version,
        file: selectedLogoFile,
      });
      setLogoSponsor(updated);
      setSelectedLogoFile(null);
      if (logoFileInputRef.current) {
        logoFileInputRef.current.value = '';
      }
      upsertCatalogItem(updated);
      setActionSuccess(`Uploaded logo for "${updated.name}".`);
    } catch (err) {
      const msg = getSponsorFriendlyErrorMessage(err);
      setLogoError(msg);
      if (msg.includes('changed elsewhere') || msg.includes('in progress')) {
        setLogoConflict(true);
      }
    } finally {
      setUploadingLogo(false);
    }
  };

  const handleDeleteLogo = async () => {
    if (!logoSponsor || !logoSponsor.logo_url || uploadingLogo || deletingLogo) return;
    setLogoError(null);
    setLogoConflict(false);
    setDeletingLogo(true);
    try {
      const updated = await deleteSponsorLogo(logoSponsor.id, logoSponsor.logo_version);
      setLogoSponsor(updated);
      upsertCatalogItem(updated);
      setActionSuccess(`Removed logo for "${updated.name}".`);
    } catch (err) {
      const msg = getSponsorFriendlyErrorMessage(err);
      setLogoError(msg);
      if (msg.includes('changed elsewhere') || msg.includes('in progress')) {
        setLogoConflict(true);
      }
    } finally {
      setDeletingLogo(false);
    }
  };

  const handleReloadLogoSponsor = async () => {
    if (!logoSponsor || reloadingLogoSponsor) return;
    setReloadingLogoSponsor(true);
    setLogoError(null);
    try {
      const fresh = await getAdminSponsor(logoSponsor.id);
      setLogoSponsor(fresh);
      setLogoConflict(false);
      upsertCatalogItem(fresh);
    } catch (err) {
      setLogoError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setReloadingLogoSponsor(false);
    }
  };

  const handleConfirmArchiveToggle = async () => {
    if (!archiveTarget || archiveBusy) return;
    setArchiveBusy(true);
    setActionError(null);
    setActionSuccess(null);
    const nextStatus = archiveTarget.status === 'active' ? 'archived' : 'active';
    try {
      const updated = await updateAdminSponsor(archiveTarget.id, { status: nextStatus });
      upsertCatalogItem(updated);
      setActionSuccess(
        nextStatus === 'archived'
          ? `Archived "${updated.name}". It is hidden from public views and new attachments.`
          : `Restored "${updated.name}" to active catalog status.`,
      );
      setArchiveTarget(null);
      retryCatalog();
    } catch (err) {
      setActionError(getSponsorFriendlyErrorMessage(err));
    } finally {
      setArchiveBusy(false);
    }
  };

  const sponsors = catalog?.data ?? [];
  const descriptionLength = countChars(formState.description.trim());

  return (
    <AdminPage>
      <AdminPageHeader
        title="Sponsors & Partners"
        titleRef={headingRef}
        description="Manage the reusable sponsor and partner catalog, transparent logos, promotional links, and homepage community partners."
        actions={
          <Button type="button" onClick={openCreateModal}>
            <Plus size={16} aria-hidden="true" />
            Add sponsor
          </Button>
        }
      />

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
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => {
                headingRef.current?.focus({ preventScroll: true });
                retryCatalog();
              }}
            >
              Retry
            </Button>
          </div>
        </Alert>
      ) : null}

      <form
        role="search"
        aria-label="Filter sponsors"
        onSubmit={(event) => {
          event.preventDefault();
          applySearch();
        }}
      >
        <AdminFilterBar>
          <AdminFilterField label="Search sponsors" htmlFor={searchInputId}>
            <Input
              id={searchInputId}
              type="search"
              value={queryText}
              placeholder="Search by sponsor name or promo..."
              onChange={(e) => setQueryText(e.target.value)}
            />
          </AdminFilterField>
          <AdminFilterField label="Catalog status" htmlFor={statusSelectId}>
            <NativeSelect
              id={statusSelectId}
              value={statusFilter}
              onChange={(e) => updateParam('status', e.target.value === 'all' ? '' : e.target.value)}
              className="w-full"
            >
              <option value="all">All statuses</option>
              <option value="active">Active only</option>
              <option value="archived">Archived only</option>
            </NativeSelect>
          </AdminFilterField>
          <AdminFilterField label="Homepage spotlight" htmlFor={partnerSelectId}>
            <NativeSelect
              id={partnerSelectId}
              value={partnerFilter}
              onChange={(e) => updateParam('partner', e.target.value === 'all' ? '' : e.target.value)}
              className="w-full"
            >
              <option value="all">All catalog entries</option>
              <option value="partners">Community partners</option>
              <option value="event_only">Event-only sponsors</option>
            </NativeSelect>
          </AdminFilterField>
        </AdminFilterBar>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 pt-2">
          <Button type="submit" variant="outline" size="sm">Search</Button>
          {filterCount > 0 || queryText ? (
            <Button type="button" variant="secondary" size="sm" onClick={clearFilters}>Clear filters</Button>
          ) : null}
          <span role="status" className="text-sm text-text-muted">{filterCount} {filterCount === 1 ? "filter" : "filters"} applied</span>
        </div>
      </form>

      <PaginatedList meta={paginationMeta} onPageChange={setPage}>
        {loadError && !catalog ? null : (loading || loadedKeys?.requestKey !== requestKey) && !catalog ? (
          <LoadingState label="Loading sponsor catalog..." />
        ) : sponsors.length === 0 ? (
          <EmptyState
            title={filterCount ? "No sponsors match your filters" : "No sponsors yet"}
            description={filterCount
              ? "Try another search or clear the filters."
              : "Create a sponsor to attach across events or spotlight on the homepage."}
            action={
              !filterCount ? <Button type="button" onClick={openCreateModal}>
                <Plus size={16} aria-hidden="true" />
                Add first sponsor
              </Button> : undefined
            }
          />
        ) : (
          <ul className="ui-m-0 grid list-none grid-cols-1 ui-gap-4 p-0 lg:grid-cols-2">
            {sponsors.map((sponsor) => {
              const safeWebsite = toSafeHttpsHref(sponsor.website_url);
              const safePromo = toSafeHttpsHref(sponsor.promo_url);
              const isArchived = sponsor.status === 'archived';
              const partnerMeta = sponsor.community_partner_tier
                ? COMMUNITY_PARTNER_TIER_META[sponsor.community_partner_tier]
                : null;

              return (
                <li key={sponsor.id} className="min-w-0">
                  <Card compact className="ui-flex h-full ui-flex-col ui-justify-between ui-gap-4">
                    <div className="ui-flex ui-flex-col ui-gap-3">
                      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                        <div className="ui-flex min-w-0 ui-items-center ui-gap-3">
                          <SponsorLogoImage
                            name={sponsor.name}
                            logoUrl={sponsor.logo_url}
                            logoWidth={sponsor.logo_width}
                            logoHeight={sponsor.logo_height}
                            size="md"
                          />
                          <div className="min-w-0 ui-flex ui-flex-col ui-gap-1">
                            <h2 className="ui-m-0 text-base font-semibold text-text-strong wrap-anywhere">
                              {sponsor.name}
                            </h2>
                            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
                              <StatusPill tone={isArchived ? 'neutral' : 'success'}>
                                {isArchived ? 'Archived' : 'Active'}
                              </StatusPill>
                              {sponsor.is_community_partner && partnerMeta ? (
                                <Badge tone={partnerMeta.badgeTone}>
                                  {partnerMeta.label} (#{sponsor.community_display_order})
                                </Badge>
                              ) : null}
                              <Badge tone="neutral">
                                {sponsor.attached_events_count}{' '}
                                {sponsor.attached_events_count === 1 ? 'event' : 'events'}
                              </Badge>
                            </div>
                          </div>
                        </div>
                      </div>

                      {sponsor.description ? (
                        <p className="ui-m-0 ui-text-sm text-text-muted wrap-anywhere">
                          {sponsor.description}
                        </p>
                      ) : null}

                      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 text-xs text-text-muted">
                        {safeWebsite ? (
                          <a
                            href={safeWebsite}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-1 font-medium text-text-strong underline underline-offset-4"
                          >
                            <ExternalLink size={13} aria-hidden="true" />
                            Website
                          </a>
                        ) : null}
                        {safePromo ? (
                          <a
                            href={safePromo}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="ui-inline-flex min-h-[44px] ui-items-center ui-gap-1 font-medium text-text-strong underline underline-offset-4"
                          >
                            <Sparkles size={13} aria-hidden="true" />
                            {sponsor.promo_label || 'Promo link'}
                          </a>
                        ) : null}
                      </div>
                    </div>

                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 border-0 border-t border-solid border-border-hairline pt-3">
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={isArchived}
                        onClick={() => openEditModal(sponsor)}
                      >
                        <Pencil size={14} aria-hidden="true" />
                        Edit
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={isArchived}
                        onClick={() => openLogoModal(sponsor)}
                      >
                        <ImagePlus size={14} aria-hidden="true" />
                        {sponsor.logo_url ? 'Logo' : 'Upload logo'}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant={isArchived ? 'secondary' : 'destructive-outline'}
                        onClick={() => setArchiveTarget(sponsor)}
                      >
                        {isArchived ? (
                          <>
                            <RotateCcw size={14} aria-hidden="true" />
                            Restore
                          </>
                        ) : (
                          <>
                            <Archive size={14} aria-hidden="true" />
                            Archive
                          </>
                        )}
                      </Button>
                    </div>
                  </Card>
                </li>
              );
            })}
          </ul>
        )}
      </PaginatedList>

      {/* Create / Edit catalog sponsor modal */}
      <Modal
        open={formOpen}
        size="md"
        title={editingSponsor ? `Edit ${editingSponsor.name}` : 'Add catalog sponsor'}
        onClose={() => {
          if (!savingForm) setFormOpen(false);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={savingForm}
              onClick={() => setFormOpen(false)}
            >
              Cancel
            </Button>
            <Button type="submit" form={modalFormId} loading={savingForm}>
              {editingSponsor ? 'Save changes' : 'Create sponsor'}
            </Button>
          </>
        }
      >
        <form id={modalFormId} onSubmit={handleSaveSponsor} className="form-stack" noValidate>
          {formError ? <Alert tone="destructive">{formError}</Alert> : null}

          <TextInput
            id={`${modalFormId}-name`}
            name="name"
            label="Sponsor or partner name"
            required
            maxLength={120}
            autoFocus
            value={formState.name}
            error={fieldErrors.name}
            onChange={(e) => {
              setFormState((prev) => ({ ...prev, name: e.target.value }));
              if (fieldErrors.name) setFieldErrors((prev) => ({ ...prev, name: '' }));
            }}
          />

          <TextareaField
            id={`${modalFormId}-description`}
            name="description"
            label="Short summary (optional)"
            rows={3}
            value={formState.description}
            error={fieldErrors.description ?? (descriptionLength > 600 ? 'Description must be no more than 600 characters.' : undefined)}
            hint={descriptionLength + ' / 600 characters'}
            persistentHint
            onChange={(e) => {
              setFormState((prev) => ({ ...prev, description: e.target.value }));
              if (fieldErrors.description) setFieldErrors((prev) => ({ ...prev, description: '' }));
            }}
          />

          <TextInput
            id={`${modalFormId}-website`}
            name="website_url"
            type="url"
            label="Website URL (optional)"
            placeholder="https://example.com"
            maxLength={500}
            value={formState.website_url}
            error={fieldErrors.website_url}
            hint="Example: https://example.com"
            onBlur={(event) => setFieldErrors((prev) => ({
              ...prev,
              website_url: validateOptionalHttpsUrl(event.target.value, 'Website URL', 500) ?? '',
            }))}
            onChange={(e) => {
              setFormState((prev) => ({ ...prev, website_url: e.target.value }));
              if (fieldErrors.website_url) setFieldErrors((prev) => ({ ...prev, website_url: '' }));
            }}
          />

          <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
            <TextInput
              id={`${modalFormId}-promo-label`}
              name="promo_label"
              label="Promo CTA label (optional)"
              placeholder="Claim credits"
              maxLength={60}
              value={formState.promo_label}
              error={fieldErrors.promo_label}
              onChange={(e) => {
                setFormState((prev) => ({ ...prev, promo_label: e.target.value }));
                if (fieldErrors.promo_label) setFieldErrors((prev) => ({ ...prev, promo_label: '' }));
              }}
            />
            <TextInput
              id={`${modalFormId}-promo-url`}
              name="promo_url"
              type="url"
              label="Promo CTA URL (optional)"
              placeholder="https://example.com/offer"
              maxLength={500}
              value={formState.promo_url}
              error={fieldErrors.promo_url}
              hint="Example: https://example.com/offer"
              onBlur={(event) => setFieldErrors((prev) => ({
                ...prev,
                promo_url: validateOptionalHttpsUrl(event.target.value, 'Promo URL', 500) ?? '',
              }))}
              onChange={(e) => {
                setFormState((prev) => ({ ...prev, promo_url: e.target.value }));
                if (fieldErrors.promo_url) setFieldErrors((prev) => ({ ...prev, promo_url: '' }));
              }}
            />
          </div>

          <div className="rounded-sm border border-solid border-border-hairline bg-surface-muted p-4 ui-flex ui-flex-col ui-gap-3">
            <div className="ui-flex ui-items-center ui-gap-2.5">
              <input
                id={`${modalFormId}-partner`}
                type="checkbox"
                checked={formState.is_community_partner}
                onChange={(e) =>
                  setFormState((prev) => ({ ...prev, is_community_partner: e.target.checked }))
                }
                className="size-5 shrink-0 cursor-pointer accent-action-primary"
              />
              <Label htmlFor={`${modalFormId}-partner`}>
                Feature as Community Partner on homepage
              </Label>
            </div>

            {formState.is_community_partner ? (
              <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
                <SelectField
                  id={`${modalFormId}-partner-tier`}
                  name="community_partner_tier"
                  label="Community partner tier"
                  value={formState.community_partner_tier}
                  onChange={(e) =>
                    setFormState((prev) => ({
                      ...prev,
                      community_partner_tier: e.target.value as CommunityPartnerTier,
                    }))
                  }
                >
                  {COMMUNITY_PARTNER_TIERS.map((tier) => (
                    <option key={tier} value={tier}>
                      {COMMUNITY_PARTNER_TIER_META[tier].label}
                    </option>
                  ))}
                </SelectField>
                <TextInput
                  id={`${modalFormId}-partner-order`}
                  name="community_display_order"
                  type="number"
                  min={0}
                  max={10000}
                  label="Homepage display order"
                  value={formState.community_display_order}
                  error={fieldErrors.community_display_order}
                  hint="Lower numbers appear earlier within the tier."
                  onChange={(e) =>
                    setFormState((prev) => ({
                      ...prev,
                      community_display_order: e.target.value,
                    }))
                  }
                />
              </div>
            ) : null}
          </div>
        </form>
      </Modal>

      {/* Logo upload / delete modal */}
      <Modal
        open={logoSponsor !== null}
        size="sm"
        title={logoSponsor ? `Logo: ${logoSponsor.name}` : 'Manage logo'}
        onClose={() => {
          if (!uploadingLogo && !deletingLogo) setLogoSponsor(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={uploadingLogo || deletingLogo}
              onClick={() => setLogoSponsor(null)}
            >
              Close
            </Button>
            {logoSponsor?.logo_url ? (
              <Button
                type="button"
                variant="destructive-outline"
                loading={deletingLogo}
                disabled={uploadingLogo}
                onClick={() => void handleDeleteLogo()}
              >
                <Trash2 size={14} aria-hidden="true" />
                Remove logo
              </Button>
            ) : null}
            <Button
              type="button"
              loading={uploadingLogo}
              disabled={!selectedLogoFile || deletingLogo}
              onClick={(e) => void handleUploadLogo(e)}
            >
              <ImagePlus size={14} aria-hidden="true" />
              Upload logo
            </Button>
          </>
        }
      >
        {logoSponsor ? (
          <div className="ui-flex ui-flex-col ui-gap-4">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-sm border border-solid border-border-hairline bg-surface-muted p-3">
              <SponsorLogoImage
                name={logoSponsor.name}
                logoUrl={logoSponsor.logo_url}
                logoWidth={logoSponsor.logo_width}
                logoHeight={logoSponsor.logo_height}
                size="lg"
              />
              <div className="ui-flex ui-flex-col ui-items-end ui-gap-1 text-xs text-text-muted">
                <Badge tone="outline">Version v{logoSponsor.logo_version}</Badge>
                {logoSponsor.logo_width && logoSponsor.logo_height ? (
                  <span>
                    {logoSponsor.logo_width}×{logoSponsor.logo_height} WebP
                  </span>
                ) : (
                  <span>No active logo uploaded</span>
                )}
              </div>
            </div>

            {logoError ? (
              <Alert tone="destructive">
                <div className="ui-flex ui-flex-col ui-gap-2">
                  <span>{logoError}</span>
                  {logoConflict ? (
                    <div>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        loading={reloadingLogoSponsor}
                        onClick={() => void handleReloadLogoSponsor()}
                      >
                        <RefreshCw size={13} aria-hidden="true" />
                        Reload latest version
                      </Button>
                    </div>
                  ) : null}
                </div>
              </Alert>
            ) : null}

            <div className="ui-flex ui-flex-col ui-gap-1.5">
              <Label htmlFor={logoFileId}>Select PNG, JPEG, or WebP logo</Label>
              <input
                ref={logoFileInputRef}
                id={logoFileId}
                type="file"
                accept={SPONSOR_LOGO_ACCEPT}
                disabled={uploadingLogo || deletingLogo}
                onChange={handleFileChange}
                className="block w-full rounded-sm border border-solid border-border-default bg-surface-base p-2 text-sm text-text-default file:mr-3 file:rounded-sm file:border-0 file:bg-surface-muted file:px-3 file:py-1.5 file:text-xs file:font-medium file:text-text-strong"
              />
              <span className="ui-text-xs text-text-subtle">
                Converted to alpha-preserving WebP (up to 512×512, max 2 MiB). SVG files are rejected.
              </span>
              {selectedLogoFile ? (
                <span className="ui-text-xs font-medium text-text-strong">
                  Ready to upload: {selectedLogoFile.name} ({formatFileSize(selectedLogoFile.size)})
                </span>
              ) : null}
            </div>
          </div>
        ) : null}
      </Modal>

      {/* Archive / Restore confirmation modal */}
      <ConfirmDialog
        open={archiveTarget !== null}
        destructive={archiveTarget?.status === 'active'}
        busy={archiveBusy}
        title={
          archiveTarget?.status === 'active'
            ? `Archive "${archiveTarget.name}"?`
            : `Restore "${archiveTarget?.name ?? 'sponsor'}"?`
        }
        description={
          archiveTarget?.status === 'active'
            ? 'Archiving removes this sponsor from public event pages, community partners, and new event attachments while preserving historical event audit logs and sent emails.'
            : 'Restoring makes this sponsor active again so it can be attached to events and displayed publicly when enabled.'
        }
        confirmLabel={archiveTarget?.status === 'active' ? 'Archive sponsor' : 'Restore sponsor'}
        onCancel={() => {
          if (!archiveBusy) setArchiveTarget(null);
        }}
        onConfirm={() => void handleConfirmArchiveToggle()}
      />
    </AdminPage>
  );
}
