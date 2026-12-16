import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { useEventStream } from '../../hooks/useEventStream';
import {
  ArrowLeft,
  ArrowRight,
  Image as ImageIcon,
  Pencil,
  Sparkles,
  Star,
  Trash2,
} from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { LoadingState } from '../ui/Feedback';
import { SelectField, TextInput, TextareaField } from '../ui/FormFields';
import { Label } from '../ui/Label';
import { Modal } from '../ui/Modal';
import {
  deleteAdminEventPhoto,
  getAdminEventPhotos,
  reorderAdminEventPhotos,
  updateAdminEventPhoto,
  updateAdminEventPhotoAlbum,
  type AlbumVisibility,
} from '../../lib/eventPhotosApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize } from '../../lib/format';
import type {
  AdminEventPhotoView,
  AdminEventPhotosOverviewView,
  AdminEventView,
} from '../../types/api';
import { AdminPhotoTakedownPanel } from './AdminPhotoTakedownPanel';
import { AdminPhotoUploadQueue } from './AdminPhotoUploadQueue';

export interface AdminEventPhotosTabProps {
  event: AdminEventView;
}

export function AdminEventPhotosTab({ event }: AdminEventPhotosTabProps) {
  const albumFormId = useId();
  const editFormId = useId();

  const [overview, setOverview] = useState<AdminEventPhotosOverviewView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [takedownRefreshKey, setTakedownRefreshKey] = useState(0);

  // Album settings form state
  const [visibility, setVisibility] = useState<AlbumVisibility>('hidden');
  const [albumNote, setAlbumNote] = useState('');
  const [photographerCredit, setPhotographerCredit] = useState('');
  const [savingAlbum, setSavingAlbum] = useState(false);

  // Photo curation modals & busy state
  const [editingPhoto, setEditingPhoto] = useState<AdminEventPhotoView | null>(null);
  const [editCaption, setEditCaption] = useState('');
  const [editAltText, setEditAltText] = useState('');
  const [editFeatured, setEditFeatured] = useState(false);
  const [savingPhotoEdit, setSavingPhotoEdit] = useState(false);

  const [deletingPhoto, setDeletingPhoto] = useState<AdminEventPhotoView | null>(null);
  const [deletingBusy, setDeletingBusy] = useState(false);
  const [reordering, setReordering] = useState(false);
  const [updatingCoverId, setUpdatingCoverId] = useState<string | null>(null);
  const overviewRef = useRef(overview);
  useEffect(() => {
    overviewRef.current = overview;
  }, [overview]);

  const syncAlbumForm = (view: AdminEventPhotosOverviewView) => {
    setVisibility((view.album.visibility as AlbumVisibility) || 'hidden');
    setAlbumNote(view.album.album_note ?? '');
    setPhotographerCredit(view.album.photographer_credit ?? '');
  };

  const loadOverview = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && overviewRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await getAdminEventPhotos(event.id, signal);
        if (signal?.aborted) return;
        setOverview(res);
        setLoadError(null);
        if (!silent) {
          syncAlbumForm(res);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted) return;
        if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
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
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadOverview(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadOverview]);

  useEventStream({
    module: 'realtime.event_resources',
    topics: [`event:${event.id}:photos`],
    onEvent: () => void loadOverview(undefined, true),
    onResync: () => void loadOverview(undefined, true),
  });

  const handleSaveAlbum = async (e: FormEvent) => {
    e.preventDefault();
    if (savingAlbum) return;
    setSavingAlbum(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminEventPhotoAlbum(event.id, {
        visibility,
        album_note: albumNote.trim() ? albumNote.trim() : null,
        photographer_credit: photographerCredit.trim() ? photographerCredit.trim() : null,
      });
      setOverview((prev) =>
        prev
          ? {
              ...prev,
              album: updated.album,
              active_count: updated.active_count,
              max_photos_per_event: updated.max_photos_per_event,
            }
          : prev,
      );
      setActionSuccess('Album settings saved.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingAlbum(false);
    }
  };

  const handlePhotoUploaded = useCallback((photo: AdminEventPhotoView) => {
    setOverview((prev) => {
      if (!prev) return prev;
      const existsIdx = prev.items.findIndex((p) => p.id === photo.id);
      const nextItems =
        existsIdx >= 0
          ? prev.items.map((p, idx) => (idx === existsIdx ? photo : p))
          : [...prev.items, photo];
      return {
        ...prev,
        items: nextItems,
        active_count: nextItems.length,
      };
    });
  }, []);

  const handleSetCover = async (photoId: string | null) => {
    if (updatingCoverId) return;
    setUpdatingCoverId(photoId ?? 'clear');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminEventPhotoAlbum(event.id, {
        cover_photo_id: photoId,
      });
      setOverview((prev) =>
        prev
          ? {
              ...prev,
              album: updated.album,
              items: prev.items.map((item) => ({
                ...item,
                is_cover: updated.album.cover_photo_id === item.id,
              })),
            }
          : prev,
      );
      setActionSuccess(photoId ? 'Cover photo updated.' : 'Cover photo cleared.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setUpdatingCoverId(null);
    }
  };

  const openEditModal = (photo: AdminEventPhotoView) => {
    setEditingPhoto(photo);
    setEditCaption(photo.caption ?? '');
    setEditAltText(photo.alt_text ?? '');
    setEditFeatured(photo.is_featured);
  };

  const handleSavePhotoEdit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editingPhoto || savingPhotoEdit) return;
    setSavingPhotoEdit(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminEventPhoto(event.id, editingPhoto.id, {
        caption: editCaption.trim() ? editCaption.trim() : null,
        alt_text: editAltText.trim() ? editAltText.trim() : null,
        is_featured: editFeatured,
      });
      setOverview((prev) =>
        prev
          ? {
              ...prev,
              items: prev.items.map((p) => (p.id === updated.id ? updated : p)),
            }
          : prev,
      );
      setEditingPhoto(null);
      setActionSuccess('Photo details updated.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingPhotoEdit(false);
    }
  };

  const handleMove = async (index: number, delta: -1 | 1) => {
    if (!overview || reordering) return;
    const targetIdx = index + delta;
    if (targetIdx < 0 || targetIdx >= overview.items.length) return;

    const reordered = [...overview.items];
    const [moved] = reordered.splice(index, 1);
    reordered.splice(targetIdx, 0, moved);

    setReordering(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const res = await reorderAdminEventPhotos(
        event.id,
        reordered.map((p) => p.id),
      );
      setOverview(res);
      setActionSuccess('Photo order updated.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReordering(false);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deletingPhoto || deletingBusy) return;
    setDeletingBusy(true);
    setActionError(null);
    setActionSuccess(null);
    const removedId = deletingPhoto.id;
    try {
      await deleteAdminEventPhoto(event.id, removedId);
      setDeletingPhoto(null);
      setTakedownRefreshKey((k) => k + 1);
      await loadOverview();
      setActionSuccess('Photo deleted and removed from the gallery.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDeletingBusy(false);
    }
  };

  if (loading && !overview) {
    return <LoadingState label="Loading event photo gallery…" />;
  }

  if (loadError && !overview) {
    return (
      <Alert
        tone="destructive"
        title="Could not load event photos"
        action={
          <Button type="button" size="sm" variant="outline" onClick={() => void loadOverview()}>
            Retry
          </Button>
        }
      >
        {loadError}
      </Alert>
    );
  }

  if (!overview) return null;

  return (
    <div className="ui-flex ui-flex-col ui-gap-5">
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      {/* 1. Album settings */}
      <Card className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h2 className="ui-m-0 text-base font-semibold text-text-strong">Album settings</h2>
            <Badge tone="neutral">
              {overview.active_count} / {overview.max_photos_per_event} photos
            </Badge>
            {overview.pending_takedown_count > 0 ? (
              <Badge tone="destructive">
                {overview.pending_takedown_count} pending removal request
                {overview.pending_takedown_count === 1 ? '' : 's'}
              </Badge>
            ) : null}
          </div>
          {overview.album.cover_photo_id ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={updatingCoverId !== null}
              onClick={() => void handleSetCover(null)}
            >
              Clear cover photo
            </Button>
          ) : null}
        </div>

        <form id={albumFormId} onSubmit={handleSaveAlbum} className="ui-flex ui-flex-col ui-gap-4">
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <SelectField
              id="admin-photo-visibility"
              label="Gallery visibility"
              value={visibility}
              onChange={(e) => setVisibility(e.target.value as AlbumVisibility)}
              hint="Hidden keeps all photos private to organizers until you are ready to share."
            >
              <option value="hidden">Hidden (organizers only)</option>
              <option value="participants_only">
                Participants only (verified attendees &amp; speakers)
              </option>
              <option value="public">Public gallery</option>
            </SelectField>

            <TextInput
              id="admin-photo-credit"
              label="Photographer credit (optional)"
              maxLength={120}
              value={photographerCredit}
              placeholder="e.g. FCAJ Media Team"
              onChange={(e) => setPhotographerCredit(e.target.value)}
            />
          </div>

          <TextareaField
            id="admin-photo-album-note"
            label="Album note (optional)"
            rows={2}
            maxLength={500}
            value={albumNote}
            placeholder="Share context or highlight notes displayed above the gallery."
            onChange={(e) => setAlbumNote(e.target.value)}
          />

          <div className="ui-flex ui-items-center ui-gap-3">
            <Button type="submit" loading={savingAlbum} disabled={savingAlbum}>
              Save album settings
            </Button>
          </div>
        </form>
      </Card>

      {/* 2. Drag-and-drop & multi-file bounded upload queue */}
      <AdminPhotoUploadQueue
        key={`${event.id}-queue`}
        eventId={event.id}
        canUpload={overview.can_upload}
        activeCount={overview.active_count}
        maxPhotosPerEvent={overview.max_photos_per_event}
        onUploaded={handlePhotoUploaded}
      />

      {/* 3. Curated photo grid */}
      <Card className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <h3 className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-base font-semibold text-text-strong">
            <ImageIcon size={16} aria-hidden="true" />
            Curated photos ({overview.items.length})
          </h3>
          <span className="ui-text-xs text-text-muted">
            Use Move earlier / Move later buttons to set display order.
          </span>
        </div>

        {overview.items.length === 0 ? (
          <p className="ui-m-0 ui-text-sm text-text-muted">
            No photos uploaded yet. Use the uploader above to add photos to this event album.
          </p>
        ) : (
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {overview.items.map((photo, index) => (
              <div
                key={photo.id}
                className="ui-flex ui-flex-col justify-between overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-muted"
              >
                <div className="relative aspect-[4/3] w-full overflow-hidden bg-surface-hover">
                  <img
                    src={photo.thumb_url}
                    alt={photo.alt_text || photo.caption || `Event photo ${index + 1}`}
                    width={photo.thumb_width}
                    height={photo.thumb_height}
                    loading="lazy"
                    decoding="async"
                    className="h-full w-full object-cover"
                  />
                  <div className="pointer-events-none absolute left-2 top-2 ui-flex ui-flex-wrap ui-gap-1">
                    {photo.is_cover ? <Badge tone="ink">Cover</Badge> : null}
                    {photo.is_featured ? (
                      <Badge tone="outline">
                        <Sparkles size={11} aria-hidden="true" />
                        Featured
                      </Badge>
                    ) : null}
                    {photo.pending_takedown_count > 0 ? (
                      <Badge tone="destructive">
                        {photo.pending_takedown_count} removal req
                      </Badge>
                    ) : null}
                  </div>
                </div>

                <div className="ui-flex ui-flex-col ui-gap-2.5 p-3">
                  <div className="ui-flex ui-flex-col ui-gap-0.5">
                    <span className="ui-text-xs ui-font-medium text-text-strong wrap-anywhere">
                      {photo.caption || 'No caption'}
                    </span>
                    <span className="ui-text-xs text-text-subtle">
                      #{index + 1} · {photo.full_width}×{photo.full_height} ·{' '}
                      {formatFileSize(photo.full_size_bytes)}
                    </span>
                  </div>

                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={index === 0 || reordering}
                      aria-label={`Move photo ${index + 1} earlier`}
                      onClick={() => void handleMove(index, -1)}
                    >
                      <ArrowLeft size={13} aria-hidden="true" />
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={index + 1 >= overview.items.length || reordering}
                      aria-label={`Move photo ${index + 1} later`}
                      onClick={() => void handleMove(index, 1)}
                    >
                      <ArrowRight size={13} aria-hidden="true" />
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant={photo.is_cover ? 'secondary' : 'outline'}
                      disabled={updatingCoverId !== null}
                      onClick={() => void handleSetCover(photo.is_cover ? null : photo.id)}
                    >
                      <Star size={13} aria-hidden="true" />
                      {photo.is_cover ? 'Cover' : 'Set cover'}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      onClick={() => openEditModal(photo)}
                    >
                      <Pencil size={13} aria-hidden="true" />
                      Edit
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="destructive"
                      aria-label={`Delete photo ${index + 1}`}
                      onClick={() => setDeletingPhoto(photo)}
                    >
                      <Trash2 size={13} aria-hidden="true" />
                    </Button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </Card>

      {/* 4. Participant removal requests */}
      <AdminPhotoTakedownPanel
        key={`${event.id}-takedowns`}
        eventId={event.id}
        refreshKey={takedownRefreshKey}
        onResolved={() => void loadOverview()}
      />

      {/* Edit metadata modal */}
      <Modal
        open={editingPhoto !== null}
        size="sm"
        title="Edit photo details"
        onClose={() => {
          if (!savingPhotoEdit) setEditingPhoto(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={savingPhotoEdit}
              onClick={() => setEditingPhoto(null)}
            >
              Cancel
            </Button>
            <Button type="submit" form={editFormId} loading={savingPhotoEdit}>
              Save changes
            </Button>
          </>
        }
      >
        <form id={editFormId} onSubmit={handleSavePhotoEdit} className="ui-flex ui-flex-col ui-gap-4">
          <TextInput
            id={`${editFormId}-caption`}
            label="Caption (optional)"
            maxLength={300}
            value={editCaption}
            placeholder="Describe the moment shown in this photo"
            onChange={(e) => setEditCaption(e.target.value)}
          />
          <TextInput
            id={`${editFormId}-alt`}
            label="Accessible alt text (optional)"
            maxLength={300}
            value={editAltText}
            placeholder="Visual description for screen readers"
            onChange={(e) => setEditAltText(e.target.value)}
          />
          <div className="ui-flex ui-items-center ui-gap-2.5">
            <Checkbox
              id={`${editFormId}-featured`}
              checked={editFeatured}
              onCheckedChange={(checked) => setEditFeatured(checked === true)}
            />
            <Label htmlFor={`${editFormId}-featured`}>
              Highlight as a featured photo
            </Label>
          </div>
        </form>
      </Modal>

      {/* Confirm delete modal */}
      <ConfirmDialog
        open={deletingPhoto !== null}
        destructive
        busy={deletingBusy}
        title="Delete photo?"
        description="This immediately hides the photo from the gallery, closes any pending removal requests on it, and schedules storage deletion."
        confirmLabel="Delete photo"
        onCancel={() => {
          if (!deletingBusy) setDeletingPhoto(null);
        }}
        onConfirm={() => void handleConfirmDelete()}
      />
    </div>
  );
}
