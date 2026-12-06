import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Input } from '../ui/Input';
import { Modal } from '../ui/Modal';
import { NativeSelect } from '../ui/NativeSelect';
import { listAdminTopicRequests, mergeAdminTopicRequest } from '../../lib/api';
import { ApiError } from '../../lib/apiError';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { MergeTopicResponseView, TopicRequestView } from '../../types/api';

export interface TopicMergeDialogProps {
  sourceTopic: TopicRequestView | null;
  candidates: TopicRequestView[];
  onClose: () => void;
  onMerged: (result: MergeTopicResponseView) => void;
}

export function TopicMergeDialog({
  sourceTopic,
  candidates,
  onClose,
  onMerged,
}: TopicMergeDialogProps) {
  return (
    <TopicMergeDialogInner
      key={sourceTopic?.id ?? 'closed'}
      sourceTopic={sourceTopic}
      candidates={candidates}
      onClose={onClose}
      onMerged={onMerged}
    />
  );
}

function TopicMergeDialogInner({
  sourceTopic,
  candidates,
  onClose,
  onMerged,
}: TopicMergeDialogProps) {
  const [search, setSearch] = useState('');
  const [extraCandidates, setExtraCandidates] = useState<TopicRequestView[]>([]);
  const [loadingSearch, setLoadingSearch] = useState(false);
  const [targetId, setTargetId] = useState('');
  const [note, setNote] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const formId = useId();
  const selectRef = useRef<HTMLSelectElement | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  const sourceId = sourceTopic?.id ?? null;

  useEffect(() => {
    if (!sourceTopic) return;
    const trimmed = search.trim();
    if (trimmed.length < 2) {
      return;
    }
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setLoadingSearch(true);
      void listAdminTopicRequests({
        q: trimmed,
        sort: 'top',
        page: 1,
        page_size: 20,
        signal: controller.signal,
      })
        .then((res) => {
          if (!controller.signal.aborted) {
            setExtraCandidates(res.data ?? []);
          }
        })
        .catch(() => {
          if (!controller.signal.aborted) {
            setExtraCandidates([]);
          }
        })
        .finally(() => {
          if (!controller.signal.aborted) {
            setLoadingSearch(false);
          }
        });
    }, 250);

    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [search, sourceTopic]);

  const displayedExtra = search.trim().length >= 2 ? extraCandidates : [];

  const combinedCandidates = (() => {
    const map = new Map<string, TopicRequestView>();
    for (const item of [...candidates, ...displayedExtra]) {
      if (
        item.id !== sourceId &&
        item.status !== 'withdrawn' &&
        !item.merged_into_topic
      ) {
        map.set(item.id, item);
      }
    }
    return Array.from(map.values());
  })();

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!sourceTopic || submitting) return;
    if (!targetId) {
      setErrorMsg('Select a canonical topic to merge into.');
      selectRef.current?.focus();
      return;
    }
    const cleanNote = note.trim();
    if (cleanNote.length > 500) {
      setErrorMsg('Moderation note must be 500 characters or fewer.');
      return;
    }

    setSubmitting(true);
    setErrorMsg(null);
    try {
      const result = await mergeAdminTopicRequest(sourceTopic.id, {
        target_topic_id: targetId,
        moderation_note: cleanNote || null,
      });
      onMerged(result);
    } catch (err) {
      setErrorMsg(
        err instanceof ApiError && err.description
          ? err.description
          : getFriendlyErrorMessage(err),
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={Boolean(sourceTopic)}
      title="Merge duplicate topic"
      initialFocusRef={searchInputRef}
      onClose={() => {
        if (!submitting) onClose();
      }}
      footer={
        <>
          <Button type="button" variant="secondary" disabled={submitting} onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" form={formId} loading={submitting}>
            Merge duplicate
          </Button>
        </>
      }
    >
      {sourceTopic ? (
        <form id={formId} className="ui-flex-col ui-gap-4" onSubmit={handleSubmit} noValidate>
          <p className="ui-m-0 text-sm text-text-muted">
            Merging <strong>{sourceTopic.title}</strong> moves unique votes, speaker interest signals,
            and linked speaker proposals into the selected canonical topic, then archives this topic
            as a single-hop duplicate redirect.
          </p>
          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
          <div className="ui-flex-col ui-gap-1">
            <label htmlFor={`${formId}-search`} className="text-sm font-medium text-text-strong">
              Find canonical topic
            </label>
            <Input
              ref={searchInputRef}
              id={`${formId}-search`}
              name="target_search"
              type="search"
              placeholder="Filter candidate topics by title..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
            {loadingSearch ? (
              <span className="text-xs text-text-subtle">Searching active topics...</span>
            ) : null}
          </div>
          <div className="ui-flex-col ui-gap-1">
            <label htmlFor={`${formId}-target`} className="text-sm font-medium text-text-strong">
              Canonical target topic
            </label>
            <NativeSelect
              ref={selectRef}
              id={`${formId}-target`}
              name="target_topic_id"
              required
              aria-invalid={Boolean(errorMsg && !targetId)}
              value={targetId}
              onChange={(e) => {
                setTargetId(e.target.value);
                setErrorMsg(null);
              }}
            >
              <option value="">Select target topic...</option>
              {combinedCandidates.map((cand) => (
                <option key={cand.id} value={cand.id}>
                  {cand.title} ({cand.vote_count} votes · {cand.status})
                </option>
              ))}
            </NativeSelect>
          </div>
          <TextareaField
            id={`${formId}-note`}
            label="Moderation note (optional)"
            rows={3}
            maxLength={500}
            placeholder="Explain why this duplicate was consolidated."
            value={note}
            onChange={(e) => {
              setNote(e.target.value);
              setErrorMsg(null);
            }}
          />
        </form>
      ) : null}
    </Modal>
  );
}
