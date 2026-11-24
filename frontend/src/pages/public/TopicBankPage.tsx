import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Lightbulb, Mic, Plus, Search, ThumbsUp } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { ContextHintBanner } from '../../components/ui/ContextHintBanner';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField, TextInput } from '../../components/ui/FormFields';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { Input } from '../../components/ui/Input';
import { useAuth } from '../../context/AuthContext';
import {
  createTopicRequest,
  listTopicRequests,
  moderateAdminTopicRequest,
  toggleTopicRequestVote,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { parseTagsInput } from '../../lib/validation';
import type { TopicRequestStatus, TopicRequestView } from '../../types/api';

const STATUS_LABELS: Record<TopicRequestStatus, string> = {
  open: 'Open voting',
  accepted_for_cfp: 'Open for CFP',
  scheduled: 'Scheduled',
  archived: 'Archived',
};

export function TopicBankPage() {
  useDocumentTitle('Community topic bank');
  const { user, isAdmin } = useAuth();

  const [items, setItems] = useState<TopicRequestView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [statusFilter, setStatusFilter] = useState<'' | TopicRequestStatus>('');
  const [searchQuery, setSearchQuery] = useState('');
  const [sortBy, setSortBy] = useState<'votes' | 'newest'>('votes');

  const [createOpen, setCreateOpen] = useState(false);
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const [tagsRaw, setTagsRaw] = useState('');
  const [creating, setCreating] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const loadTopics = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setLoading(true);
    setError(null);
    try {
      const res = await listTopicRequests({
        status: statusFilter || undefined,
        q: searchQuery.trim() || undefined,
        sort: sortBy,
        page_size: 50,
        signal,
      });
      setItems(Array.isArray(res?.data) ? res.data : []);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, [searchQuery, sortBy, statusFilter]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadTopics(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadTopics]);

  const handleCreateTopic = async (e: FormEvent) => {
    e.preventDefault();
    if (!user || creating) return;
    setFormError(null);
    const cleanTitle = title.trim();
    if (cleanTitle.length < 5) {
      setFormError('Topic title must be at least 5 characters.');
      return;
    }
    const parsedTags = parseTagsInput(tagsRaw);
    if (parsedTags.error) {
      setFormError(parsedTags.error);
      return;
    }
    setCreating(true);
    try {
      const created = await createTopicRequest({
        title: cleanTitle,
        description: description.trim() || null,
        tags: parsedTags.tags,
      });
      setItems((prev) => [created, ...prev]);
      setTitle('');
      setDescription('');
      setTagsRaw('');
      setCreateOpen(false);
    } catch (err) {
      setFormError(getFriendlyErrorMessage(err));
    } finally {
      setCreating(false);
    }
  };

  const handleVote = async (topicId: string) => {
    if (!user) return;
    try {
      const res = await toggleTopicRequestVote(topicId);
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

  const handleModerate = async (topicId: string, nextStatus: TopicRequestStatus) => {
    if (!isAdmin) return;
    try {
      const updated = await moderateAdminTopicRequest(topicId, { status: nextStatus });
      setItems((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    }
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4 border-0 border-b border-solid border-border-hairline pb-6">
        <div>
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
        {user ? (
          <Button onClick={() => setCreateOpen((v) => !v)}>
            <Plus className="size-ext-16" aria-hidden="true" />
            {createOpen ? 'Hide form' : 'Suggest a topic'}
          </Button>
        ) : (
          <Button asChild variant="outline">
            <Link to="/login?next=%2Ftopic-bank">Sign in to suggest or vote</Link>
          </Button>
        )}
      </header>

      <ContextHintBanner
        hintKey="topic_bank.welcome"
        title="How the Topic Bank connects attendees and speakers"
        description="Community requests with strong upvotes help organizers shape upcoming workshops and let speakers pre-fill CFP proposals directly."
      />

      {createOpen && user ? (
        <Card>
          <h2 className="section-title mb-2 flex items-center gap-2">
            <Lightbulb className="size-5" aria-hidden="true" />
            Suggest a topic
          </h2>
          {formError ? <Alert tone="destructive" className="mb-3">{formError}</Alert> : null}
          <form className="form-stack" onSubmit={handleCreateTopic} noValidate>
            <TextInput
              id="topic-bank-title"
              label="Topic title"
              required
              maxLength={160}
              placeholder="e.g. Zero-downtime PostgreSQL 17 upgrades in production"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
            <TextareaField
              id="topic-bank-desc"
              label="Why is this topic useful? (optional)"
              rows={3}
              maxLength={2000}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
            <TextInput
              id="topic-bank-tags"
              label="Topic tags (comma-separated, optional)"
              placeholder="postgres, databases, aws"
              value={tagsRaw}
              onChange={(e) => setTagsRaw(e.target.value)}
            />
            <div className="ui-flex justify-end gap-2">
              <Button type="button" variant="secondary" onClick={() => setCreateOpen(false)}>Cancel</Button>
              <Button type="submit" loading={creating}>Post topic request</Button>
            </div>
          </form>
        </Card>
      ) : null}

      <div className="grid grid-cols-1 ui-gap-3 md:grid-cols-3">
        <label className="ui-flex ui-items-center gap-2 min-w-0">
          <Search className="size-ext-16 text-text-muted shrink-0" aria-hidden="true" />
          <Input
            type="search"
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

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading ? (
        <LoadingState label="Loading community topics..." />
      ) : items.length === 0 ? (
        <EmptyState
          title="No topic requests match your filter"
          description="Try clearing your search or suggest a new talk topic above."
        />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-3">
          {items.map((item) => (
            <Card key={item.id} compact className="wave5-deferred-card">
              <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
                <div className="min-w-0 flex-1">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Badge tone={item.status === 'accepted_for_cfp' ? 'ink' : 'outline'}>
                      {STATUS_LABELS[item.status]}
                    </Badge>
                    {item.tags.map((tag) => (
                      <Badge key={tag} tone="neutral">#{tag}</Badge>
                    ))}
                  </div>
                  <h2 className="ui-m-0 mt-2 text-lg font-semibold text-text-strong">{item.title}</h2>
                  {item.description ? (
                    <p className="ui-m-0 mt-1 text-sm text-text-muted">{item.description}</p>
                  ) : null}
                  <p className="ui-m-0 mt-2 text-xs text-text-subtle">
                    Requested by {item.author.name} · {formatEventDateTime(item.created_at)}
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
                    disabled={!user}
                    aria-pressed={item.viewer_has_voted}
                    onClick={() => void handleVote(item.id)}
                  >
                    <ThumbsUp className="size-ext-16" aria-hidden="true" />
                    <span className="tabular-nums">{item.vote_count}</span>
                  </Button>

                  {item.target_event && item.status === 'accepted_for_cfp' ? (
                    <Button asChild size="sm" variant="secondary">
                      <Link to={`/events/${item.target_event.id}/apply?topic_request_id=${encodeURIComponent(item.id)}&title=${encodeURIComponent(item.title)}`}>
                        <Mic className="size-ext-16" aria-hidden="true" />
                        Propose talk
                      </Link>
                    </Button>
                  ) : null}

                  {isAdmin ? (
                    <NativeSelect
                      aria-label={`Change status for ${item.title}`}
                      value={item.status}
                      onChange={(e) => void handleModerate(item.id, e.target.value as TopicRequestStatus)}
                    >
                      <option value="open">Open voting</option>
                      <option value="accepted_for_cfp">Open for CFP</option>
                      <option value="scheduled">Scheduled</option>
                      <option value="archived">Archived</option>
                    </NativeSelect>
                  ) : null}
                </div>
              </div>
            </Card>
          ))}
        </div>
      )}
    </div>
  );
}
