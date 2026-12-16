import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Lightbulb, Mic, Pencil, Plus, Search, ThumbsUp, Undo2, Users } from 'lucide-react';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { ContextHintBanner } from '../../components/ui/ContextHintBanner';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Field, TextareaField } from '../../components/ui/FormFields';
import { Input } from '../../components/ui/Input';
import { Modal } from '../../components/ui/Modal';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { TagMultiSelect } from '../../components/ui/TagMultiSelect';
import { useAuth } from '../../context/AuthContext';
import {
  createTopicRequest,
  getTagSuggestions,
  getTopicRequest,
  listSimilarTopics,
  listTopicRequests,
  removeTopicSpeakerInterest,
  toggleTopicRequestVote,
  updateTopicRequest,
  upsertTopicSpeakerInterest,
  withdrawTopicRequest,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  SimilarTopicView,
  TagSuggestionView,
  TopicRequestStatus,
  TopicRequestView,
} from '../../types/api';

const STATUS_LABELS: Record<TopicRequestStatus, string> = {
  open: 'Open voting',
  accepted_for_cfp: 'Open for CFP',
  scheduled: 'Scheduled',
  archived: 'Archived',
  withdrawn: 'Withdrawn',
};

const MAX_TOPIC_TAGS = 5;

export function TopicBankPage() {
  useDocumentTitle('Community topic bank');
  const { user, isAdmin } = useAuth();
  const { topicId: routeTopicId } = useParams<{ topicId?: string }>();
  const [searchParams] = useSearchParams();
  const queryTopicId = searchParams.get('topic_id') || undefined;
  const activeDetailId = routeTopicId || queryTopicId;

  const [items, setItems] = useState<TopicRequestView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [statusFilter, setStatusFilter] = useState<'' | TopicRequestStatus>('');
  const [tagFilter, setTagFilter] = useState('');
  const [searchQuery, setSearchQuery] = useState('');
  const [sortBy, setSortBy] = useState<'votes' | 'newest'>('votes');
  const [tagSuggestions, setTagSuggestions] = useState<TagSuggestionView[]>([]);

  const [createOpen, setCreateOpen] = useState(false);
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [selectedTags, setSelectedTags] = useState<string[]>([]);
  const [creating, setCreating] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [similarTopics, setSimilarTopics] = useState<SimilarTopicView[]>([]);
  const createTitleRef = useRef<HTMLInputElement | null>(null);

  const [editTopic, setEditTopic] = useState<TopicRequestView | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editDescription, setEditDescription] = useState('');
  const [editTags, setEditTags] = useState<string[]>([]);
  const [editSaving, setEditSaving] = useState(false);
  const [editError, setEditError] = useState<string | null>(null);
  const editFormId = useId();
  const editTitleRef = useRef<HTMLInputElement | null>(null);

  const [speakerTopic, setSpeakerTopic] = useState<TopicRequestView | null>(null);
  const [speakerNote, setSpeakerNote] = useState('');
  const [speakerSaving, setSpeakerSaving] = useState(false);
  const [speakerError, setSpeakerError] = useState<string | null>(null);
  const speakerFormId = useId();
  const speakerNoteRef = useRef<HTMLTextAreaElement | null>(null);

  const [withdrawTarget, setWithdrawTarget] = useState<TopicRequestView | null>(null);
  const [withdrawing, setWithdrawing] = useState(false);
  const [withdrawError, setWithdrawError] = useState<string | null>(null);
  const hasLoadedRef = useRef(false);

  useEffect(() => {
    const controller = new AbortController();
    void getTagSuggestions(controller.signal)
      .then((res) => {
        if (!controller.signal.aborted && Array.isArray(res?.tags)) {
          setTagSuggestions(res.tags);
        }
      })
      .catch(() => {
        // Best-effort suggestions: callers may mock topic bank endpoints without tags API.
      });
    return () => controller.abort();
  }, []);

  const loadTopics = useCallback(async (signal?: AbortSignal, silent = false) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      if (routeTopicId) {
        const detail = await getTopicRequest(routeTopicId, signal);
        if (!signal?.aborted) {
          setItems(detail ? [detail] : []);
          hasLoadedRef.current = true;
        }
      } else {
        const res = await listTopicRequests({
          topic_id: queryTopicId,
          status: queryTopicId ? undefined : statusFilter || undefined,
          tag: queryTopicId ? undefined : tagFilter || undefined,
          q: queryTopicId ? undefined : searchQuery.trim() || undefined,
          sort: sortBy,
          page_size: 50,
          signal,
        });
        if (!signal?.aborted) {
          setItems(Array.isArray(res?.data) ? res.data : []);
          hasLoadedRef.current = true;
        }
      }
    } catch (err) {
      if (!signal?.aborted && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) setLoading(false);
    }
  }, [queryTopicId, routeTopicId, searchQuery, sortBy, statusFilter, tagFilter]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadTopics(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadTopics]);

  useEventStream({
    module: 'realtime.community',
    topics: ['public:topics'],
    onEvent: () => void loadTopics(undefined, true),
    onResync: () => void loadTopics(undefined, true),
  });

  useEffect(() => {
    const clean = title.trim();
    if (!createOpen || clean.length < 3) {
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void listSimilarTopics(clean, controller.signal)
        .then((res) => {
          if (!controller.signal.aborted && Array.isArray(res?.items)) {
            setSimilarTopics(res.items);
          }
        })
        .catch(() => {
          if (!controller.signal.aborted) setSimilarTopics([]);
        });
    }, 350);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [createOpen, title]);

  const displayedSimilarTopics = createOpen && title.trim().length >= 3 ? similarTopics : [];

  const handleCreateTopic = async (e: FormEvent) => {
    e.preventDefault();
    if (!user || creating) return;
    setFormError(null);
    setStatusMessage(null);
    const cleanTitle = title.trim();
    if (cleanTitle.length < 5) {
      setFormError('Topic title must be at least 5 characters.');
      createTitleRef.current?.focus();
      return;
    }
    setCreating(true);
    try {
      const created = await createTopicRequest({
        title: cleanTitle,
        description: description.trim() || null,
        tags: selectedTags,
      });
      setItems((prev) => [created, ...prev]);
      setTitle('');
      setDescription('');
      setSelectedTags([]);
      setSimilarTopics([]);
      setCreateOpen(false);
      setStatusMessage('Topic request posted to the community bank.');
    } catch (err) {
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setCreating(false);
    }
  };

  const handleVote = async (targetId: string) => {
    if (!user) return;
    setError(null);
    try {
      const res = await toggleTopicRequestVote(targetId);
      setItems((prev) =>
        prev.map((item) =>
          item.id === res.id
            ? { ...item, vote_count: res.vote_count, viewer_has_voted: res.viewer_has_voted }
            : item,
        ),
      );
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    }
  };

  const openEditModal = (topic: TopicRequestView) => {
    setEditTopic(topic);
    setEditTitle(topic.title);
    setEditDescription(topic.description ?? '');
    setEditTags(topic.tags);
    setEditError(null);
  };

  const handleSaveEdit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editTopic || editSaving) return;
    const cleanTitle = editTitle.trim();
    if (cleanTitle.length < 5) {
      setEditError('Topic title must be at least 5 characters.');
      editTitleRef.current?.focus();
      return;
    }
    setEditSaving(true);
    setEditError(null);
    try {
      const updated = await updateTopicRequest(editTopic.id, {
        title: cleanTitle,
        description: editDescription.trim() || null,
        tags: editTags,
      });
      setItems((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
      setEditTopic(null);
      setStatusMessage('Topic request updated.');
    } catch (err) {
      setEditError(getFriendlyErrorMessage(err));
    } finally {
      setEditSaving(false);
    }
  };

  const openSpeakerModal = (topic: TopicRequestView) => {
    setSpeakerTopic(topic);
    setSpeakerNote(topic.viewer_speaker_interest_note ?? '');
    setSpeakerError(null);
  };

  const handleSaveSpeakerInterest = async (e: FormEvent) => {
    e.preventDefault();
    if (!speakerTopic || speakerSaving) return;
    const cleanNote = speakerNote.trim();
    if (cleanNote.length > 300) {
      setSpeakerError('Speaker pitch note must be 300 characters or fewer.');
      speakerNoteRef.current?.focus();
      return;
    }
    setSpeakerSaving(true);
    setSpeakerError(null);
    try {
      const res = await upsertTopicSpeakerInterest(speakerTopic.id, {
        note: cleanNote || null,
      });
      setItems((prev) =>
        prev.map((item) =>
          item.id === res.id
            ? {
                ...item,
                speaker_interest_count: res.speaker_interest_count,
                viewer_has_speaker_interest: res.viewer_has_speaker_interest,
                viewer_speaker_interest_note: res.note,
              }
            : item,
        ),
      );
      setSpeakerTopic(null);
      setStatusMessage('Speaker interest recorded.');
    } catch (err) {
      setSpeakerError(getFriendlyErrorMessage(err));
    } finally {
      setSpeakerSaving(false);
    }
  };

  const handleRemoveSpeakerInterest = async () => {
    if (!speakerTopic || speakerSaving) return;
    setSpeakerSaving(true);
    setSpeakerError(null);
    try {
      const res = await removeTopicSpeakerInterest(speakerTopic.id);
      setItems((prev) =>
        prev.map((item) =>
          item.id === res.id
            ? {
                ...item,
                speaker_interest_count: res.speaker_interest_count,
                viewer_has_speaker_interest: false,
                viewer_speaker_interest_note: null,
              }
            : item,
        ),
      );
      setSpeakerTopic(null);
      setStatusMessage('Speaker interest removed.');
    } catch (err) {
      setSpeakerError(getFriendlyErrorMessage(err));
    } finally {
      setSpeakerSaving(false);
    }
  };

  const handleConfirmWithdraw = async () => {
    if (!withdrawTarget || withdrawing) return;
    setWithdrawing(true);
    setWithdrawError(null);
    try {
      const withdrawn = await withdrawTopicRequest(withdrawTarget.id);
      setItems((prev) =>
        activeDetailId
          ? prev.map((item) => (item.id === withdrawn.id ? withdrawn : item))
          : prev.filter((item) => item.id !== withdrawn.id),
      );
      setWithdrawTarget(null);
      setStatusMessage('Topic request withdrawn.');
    } catch (err) {
      setWithdrawError(getFriendlyErrorMessage(err));
    } finally {
      setWithdrawing(false);
    }
  };

  const createErrorId = 'topic-bank-create-error';
  const editErrorId = `${editFormId}-error`;
  const speakerErrorId = `${speakerFormId}-error`;
  const displayedItems = activeDetailId
    ? items.filter((item) => item.id === activeDetailId)
    : items;

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4 border-0 border-b border-solid border-border-hairline pb-6">
        <div className="min-w-0 flex-1 basis-96">
          <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">
            Demand-driven CFP
          </p>
          <h1 className="ui-m-0 pt-2 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
            Community topic bank
          </h1>
          <p className="ui-m-0 mt-2 text-text-muted">
            Suggest talk topics you want to learn about, upvote requests, or claim a high-demand topic as a speaker.
          </p>
        </div>
        <div className="ui-flex ui-flex-wrap ui-gap-2">
          <Button asChild variant="outline">
            <Link to="/events">Browse events</Link>
          </Button>
          {isAdmin ? (
            <Button asChild variant="outline">
              <Link to="/admin/topic-bank">Moderate in admin</Link>
            </Button>
          ) : null}
          {activeDetailId ? (
            <Button asChild variant="outline">
              <Link to="/topic-bank">View all topics</Link>
            </Button>
          ) : user ? (
            <Button
              type="button"
              onClick={() => setCreateOpen((v) => !v)}
              aria-expanded={createOpen}
            >
              <Plus className="size-ext-16" aria-hidden="true" />
              {createOpen ? 'Hide form' : 'Suggest a topic'}
            </Button>
          ) : (
            <Button asChild variant="outline">
              <Link to="/login?next=%2Ftopic-bank">Sign in to suggest or vote</Link>
            </Button>
          )}
        </div>
      </header>

      <ContextHintBanner
        hintKey="topic_bank.welcome"
        title="How the Topic Bank connects attendees and speakers"
        description="Community requests with strong upvotes help organizers shape upcoming workshops and let speakers pre-fill CFP proposals directly."
      />

      {statusMessage ? (
        <div role="status" aria-live="polite">
          <Alert tone="success">{statusMessage}</Alert>
        </div>
      ) : null}

      {!activeDetailId && createOpen && user ? (
        <Card>
          <h2 className="section-title mb-2 flex items-center gap-2">
            <Lightbulb className="size-5" aria-hidden="true" />
            Suggest a topic
          </h2>
          {formError ? (
            <div id={createErrorId}>
              <Alert tone="destructive" className="mb-3">
                {formError}
              </Alert>
            </div>
          ) : null}
          <form className="form-stack" onSubmit={handleCreateTopic} noValidate>
            <Field id="topic-bank-title" label="Topic title" required>
              <Input
                ref={createTitleRef}
                id="topic-bank-title"
                name="title"
                required
                minLength={5}
                maxLength={160}
                aria-invalid={formError ? true : false}
                aria-describedby={formError ? createErrorId : undefined}
                placeholder="e.g. Zero-downtime PostgreSQL 17 upgrades in production"
                value={title}
                onChange={(e) => {
                  setTitle(e.target.value);
                  setFormError(null);
                }}
              />
            </Field>

            {displayedSimilarTopics.length > 0 ? (
              <div
                className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3"
                role="region"
                aria-label="Similar topics already requested"
              >
                <p className="ui-m-0 text-xs font-medium text-text-strong">
                  Similar topics already requested — consider upvoting instead:
                </p>
                <ul className="ui-m-0 mt-2 flex flex-col gap-1 list-none p-0 text-sm">
                  {displayedSimilarTopics.map((match) => (
                    <li key={match.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between gap-2">
                      <Link to={`/topic-bank/${encodeURIComponent(match.id)}`} className="underline underline-offset-4">
                        {match.title}
                      </Link>
                      <span className="text-xs text-text-muted tabular-nums">
                        {STATUS_LABELS[match.status]} · {match.vote_count} votes
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}

            <TextareaField
              id="topic-bank-desc"
              name="description"
              label="Why is this topic useful? (optional)"
              rows={3}
              maxLength={2000}
              value={description}
              onChange={(e) => {
                setDescription(e.target.value);
                setFormError(null);
              }}
            />

            <TagMultiSelect
              id="topic-bank-tags"
              label="Topic tags (optional)"
              value={selectedTags}
              onChange={setSelectedTags}
              suggestions={tagSuggestions}
              maxTags={MAX_TOPIC_TAGS}
              hint="Pick canonical AWS focus tags or add up to 5 lowercase custom tags."
            />

            <div className="ui-flex justify-end gap-2">
              <Button type="button" variant="secondary" onClick={() => setCreateOpen(false)}>
                Cancel
              </Button>
              <Button type="submit" loading={creating}>
                Post topic request
              </Button>
            </div>
          </form>
        </Card>
      ) : null}

      {!activeDetailId ? (
        <search>
          <div className="grid grid-cols-1 ui-gap-3 md:grid-cols-3">
            <label className="ui-flex ui-items-center gap-2 min-w-0">
              <Search className="size-ext-16 text-text-muted shrink-0" aria-hidden="true" />
              <Input
                type="search"
                name="q"
                aria-label="Search topic requests"
                placeholder="Search topics..."
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
              />
            </label>
            <NativeSelect
              aria-label="Filter by topic status"
              value={statusFilter}
              onChange={(e) => setStatusFilter(e.target.value as '' | TopicRequestStatus)}
            >
              <option value="">All statuses</option>
              <option value="open">Open voting</option>
              <option value="accepted_for_cfp">Open for CFP</option>
              <option value="scheduled">Scheduled</option>
              <option value="archived">Archived</option>
              {user ? <option value="withdrawn">My withdrawn</option> : null}
            </NativeSelect>
            <NativeSelect
              aria-label="Sort topics"
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as 'votes' | 'newest')}
            >
              <option value="votes">Most voted</option>
              <option value="newest">Newest first</option>
            </NativeSelect>
          </div>
          {tagFilter ? (
            <div className="ui-flex ui-items-center ui-gap-2 mt-3">
              <span className="text-xs text-text-muted">Filtered by tag:</span>
              <Badge tone="neutral">#{tagFilter}</Badge>
              <Button type="button" size="sm" variant="secondary" onClick={() => setTagFilter('')}>
                Clear tag
              </Button>
            </div>
          ) : null}
        </search>
      ) : null}

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading ? (
        <LoadingState label="Loading community topics..." />
      ) : displayedItems.length === 0 ? (
        <EmptyState
          title={activeDetailId ? 'Topic request unavailable' : 'No topic requests match your filter'}
          description={activeDetailId ? undefined : 'Try clearing your search or suggest a new talk topic above.'}
        />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-3">
          {displayedItems.map((item) => {
            const isMerged = Boolean(item.merged_into_topic);
            const voteDisabled =
              !user || item.status === 'archived' || item.status === 'withdrawn' || isMerged;
            const speakerInterestAllowed =
              Boolean(user) &&
              !isMerged &&
              (item.status === 'open' || item.status === 'accepted_for_cfp');

            return (
              <Card key={item.id} compact className="wave5-deferred-card">
                {item.merged_into_topic ? (
                  <Alert tone="info" className="ui-mb-3">
                    This topic was merged into{' '}
                    <Link
                      to={`/topic-bank/${encodeURIComponent(item.merged_into_topic.id)}`}
                      className="font-medium underline underline-offset-4"
                    >
                      {item.merged_into_topic.title}
                    </Link>
                    . Votes and speaker interest now count toward that topic.
                  </Alert>
                ) : null}

                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
                  <div className="min-w-0 flex-1">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <Badge tone={item.status === 'accepted_for_cfp' ? 'ink' : 'outline'}>
                        {STATUS_LABELS[item.status]}
                      </Badge>
                      {item.tags.map((tag) => (
                        <button
                          key={tag}
                          type="button"
                          onClick={() => {
                            if (!activeDetailId) setTagFilter(tag);
                          }}
                          className="rounded-sm border-0 bg-transparent p-0 text-inherit"
                        >
                          <Badge tone="neutral">#{tag}</Badge>
                        </button>
                      ))}
                    </div>

                    <h2 className="ui-m-0 mt-2 text-lg font-semibold text-text-strong">
                      {activeDetailId ? (
                        item.title
                      ) : (
                        <Link
                          to={`/topic-bank/${encodeURIComponent(item.id)}`}
                          className="underline-offset-4 hover:underline"
                        >
                          {item.title}
                        </Link>
                      )}
                    </h2>

                    {item.description ? (
                      <p className="ui-m-0 mt-1 text-sm text-text-muted">{item.description}</p>
                    ) : null}

                    {item.moderation_note ? (
                      <p className="ui-m-0 mt-2 rounded-sm border-0 border-l-2 border-solid border-border-hairline pl-3 text-xs text-text-muted">
                        <strong>Organizer note:</strong> {item.moderation_note}
                      </p>
                    ) : null}

                    <p className="ui-m-0 mt-2 text-xs text-text-subtle">
                      Requested by {item.author.name} · {formatEventDateTime(item.created_at)}
                      {' · '}
                      <span className="inline-flex items-center gap-1 tabular-nums">
                        <Users className="size-3.5" aria-hidden="true" />
                        {item.speaker_interest_count} interested{' '}
                        {item.speaker_interest_count === 1 ? 'speaker' : 'speakers'}
                      </span>
                      {item.target_event ? (
                        <>
                          {' · '}
                          <Link to={`/events/${item.target_event.id}`} className="underline">
                            {item.target_event.title}
                          </Link>
                        </>
                      ) : null}
                    </p>
                  </div>

                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Button
                      type="button"
                      size="sm"
                      variant={item.viewer_has_voted ? 'primary' : 'outline'}
                      disabled={voteDisabled}
                      aria-pressed={item.viewer_has_voted}
                      onClick={() => void handleVote(item.id)}
                    >
                      <ThumbsUp className="size-ext-16" aria-hidden="true" />
                      <span className="tabular-nums">{item.vote_count}</span>
                    </Button>

                    {speakerInterestAllowed ? (
                      <Button
                        type="button"
                        size="sm"
                        variant={item.viewer_has_speaker_interest ? 'secondary' : 'outline'}
                        onClick={() => openSpeakerModal(item)}
                      >
                        <Mic className="size-ext-16" aria-hidden="true" />
                        {item.viewer_has_speaker_interest ? 'Speaking interest saved' : 'I can speak on this'}
                      </Button>
                    ) : null}

                    {item.is_author && item.status === 'open' ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => openEditModal(item)}
                      >
                        <Pencil className="size-ext-16" aria-hidden="true" />
                        Edit
                      </Button>
                    ) : null}

                    {item.can_withdraw ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => {
                          setWithdrawError(null);
                          setWithdrawTarget(item);
                        }}
                      >
                        <Undo2 className="size-ext-16" aria-hidden="true" />
                        Withdraw
                      </Button>
                    ) : null}

                    {item.target_event && item.status === 'accepted_for_cfp' ? (
                      <Button asChild size="sm" variant="secondary">
                        <Link
                          to={`/events/${item.target_event.id}/apply?topic_request_id=${encodeURIComponent(item.id)}&title=${encodeURIComponent(item.title)}`}
                        >
                          <Mic className="size-ext-16" aria-hidden="true" />
                          Propose talk
                        </Link>
                      </Button>
                    ) : null}
                  </div>
                </div>
              </Card>
            );
          })}
        </div>
      )}

      <Modal
        open={Boolean(editTopic)}
        title="Edit topic request"
        initialFocusRef={editTitleRef}
        onClose={() => {
          if (!editSaving) setEditTopic(null);
        }}
        footer={
          <>
            <Button
              type="button"
              variant="secondary"
              disabled={editSaving}
              onClick={() => setEditTopic(null)}
            >
              Cancel
            </Button>
            <Button type="submit" form={editFormId} loading={editSaving}>
              Save changes
            </Button>
          </>
        }
      >
        <form id={editFormId} className="ui-flex-col ui-gap-4" onSubmit={handleSaveEdit} noValidate>
          {editError ? (
            <div id={editErrorId}>
              <Alert tone="destructive">{editError}</Alert>
            </div>
          ) : null}
          <Field id={`${editFormId}-title`} label="Topic title" required>
            <Input
              ref={editTitleRef}
              id={`${editFormId}-title`}
              name="title"
              required
              minLength={5}
              maxLength={160}
              aria-invalid={editError ? true : false}
              aria-describedby={editError ? editErrorId : undefined}
              value={editTitle}
              onChange={(e) => {
                setEditTitle(e.target.value);
                setEditError(null);
              }}
            />
          </Field>
          <TextareaField
            id={`${editFormId}-desc`}
            name="description"
            label="Description (optional)"
            rows={3}
            maxLength={2000}
            value={editDescription}
            onChange={(e) => setEditDescription(e.target.value)}
          />
          <TagMultiSelect
            id={`${editFormId}-tags`}
            label="Topic tags"
            value={editTags}
            onChange={setEditTags}
            suggestions={tagSuggestions}
            maxTags={MAX_TOPIC_TAGS}
          />
        </form>
      </Modal>

      <Modal
        open={Boolean(speakerTopic)}
        title="Offer to speak on this topic"
        initialFocusRef={speakerNoteRef}
        onClose={() => {
          if (!speakerSaving) setSpeakerTopic(null);
        }}
        footer={
          <>
            {speakerTopic?.viewer_has_speaker_interest ? (
              <Button
                type="button"
                variant="destructive"
                disabled={speakerSaving}
                onClick={() => void handleRemoveSpeakerInterest()}
              >
                Remove interest
              </Button>
            ) : null}
            <Button
              type="button"
              variant="secondary"
              disabled={speakerSaving}
              onClick={() => setSpeakerTopic(null)}
            >
              Cancel
            </Button>
            <Button type="submit" form={speakerFormId} loading={speakerSaving}>
              Save speaker interest
            </Button>
          </>
        }
      >
        {speakerTopic ? (
          <form
            id={speakerFormId}
            className="ui-flex-col ui-gap-4"
            onSubmit={handleSaveSpeakerInterest}
            noValidate
          >
            <p className="ui-m-0 text-sm text-text-muted">
              Let organizers know you are interested in speaking on <strong>{speakerTopic.title}</strong>.
            </p>
            {speakerError ? (
              <div id={speakerErrorId}>
                <Alert tone="destructive">{speakerError}</Alert>
              </div>
            ) : null}
            <TextareaField
              ref={speakerNoteRef}
              id={`${speakerFormId}-note`}
              name="note"
              label="Optional pitch note (up to 300 characters)"
              rows={3}
              maxLength={300}
              aria-invalid={speakerError ? true : false}
              aria-describedby={speakerError ? speakerErrorId : undefined}
              placeholder="Share your angle, demo idea, or experience with this topic."
              value={speakerNote}
              onChange={(e) => {
                setSpeakerNote(e.target.value);
                setSpeakerError(null);
              }}
            />
          </form>
        ) : null}
      </Modal>

      <ConfirmDialog
        open={Boolean(withdrawTarget)}
        title="Withdraw topic request?"
        destructive
        busy={withdrawing}
        confirmLabel="Withdraw topic"
        description={
          withdrawTarget ? (
            <>
              <p className="ui-m-0">
                Withdraw <strong>{withdrawTarget.title}</strong> from the public topic bank?
                This can only be done before an organizer accepts it or speakers link proposals.
              </p>
              {withdrawError ? (
                <Alert tone="destructive" className="ui-mt-3">
                  {withdrawError}
                </Alert>
              ) : null}
            </>
          ) : null
        }
        onConfirm={() => void handleConfirmWithdraw()}
        onCancel={() => {
          if (!withdrawing) {
            setWithdrawTarget(null);
            setWithdrawError(null);
          }
        }}
      />
    </div>
  );
}
