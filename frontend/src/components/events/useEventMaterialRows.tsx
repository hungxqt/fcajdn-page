import { useMemo, useState, type ReactNode } from 'react';
import { Presentation, ScrollText, Video } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { useAuth } from '../../context/AuthContext';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize } from '../../lib/format';
import { loginPath } from '../../lib/redirect';
import {
  extractPresignedDownloadUrl,
  getProgramSharedSlideDownloadUrl,
} from '../../lib/submissionFilesApi';
import { RESOURCE_URL_MAX_LENGTH, toSafeHttpsHref } from '../../lib/validation';
import type { EventView, ListResponse, PublicProgramItemView } from '../../types/api';
import { ExternalAction, HubRow } from './EventMaterialsList';

export interface EventMaterialRows {
  /** Recording, recap and per-talk slides, recordings and repositories that are published. */
  rows: ReactNode[];
  slideDownloadError: string | null;
}

/**
 * The published materials of an event as list rows, shared by the "After this event" hub and the
 * materials list shown before and during the event. Slides follow the API's `can_download`.
 */
export function useEventMaterialRows({
  event,
  program,
  eventPath,
}: {
  event: EventView;
  program: ListResponse<PublicProgramItemView> | null;
  eventPath: string;
}): EventMaterialRows {
  const { user } = useAuth();
  const [eventRecapOpen, setEventRecapOpen] = useState(false);
  const [downloadingSlideId, setDownloadingSlideId] = useState<string | null>(null);
  const [slideDownloadError, setSlideDownloadError] = useState<string | null>(null);

  const eventRecordingHref = toSafeHttpsHref(event.recording_url, RESOURCE_URL_MAX_LENGTH);
  const eventRecapText = event.recap_markdown?.trim() ?? '';
  const talkMaterials = useMemo(
    () =>
      (program?.data ?? [])
        .map((item) => ({
          item,
          recordingHref: toSafeHttpsHref(item.recording_url, RESOURCE_URL_MAX_LENGTH),
          repoHref: toSafeHttpsHref(item.repo_url, RESOURCE_URL_MAX_LENGTH),
        }))
        .filter((entry) => Boolean(entry.item.shared_slide || entry.recordingHref || entry.repoHref)),
    [program],
  );

  const handleDownloadSlide = async (submissionId: string) => {
    setDownloadingSlideId(submissionId);
    setSlideDownloadError(null);
    try {
      const res = await getProgramSharedSlideDownloadUrl(event.id, submissionId);
      const url = extractPresignedDownloadUrl(res);
      if (!url) {
        throw new Error('The server did not return a download link.');
      }
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setSlideDownloadError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingSlideId(null);
    }
  };

  const rows: ReactNode[] = [];
  if (eventRecordingHref) {
    rows.push(
      <HubRow
        key="event-recording"
        icon={Video}
        title="Event recording"
        description="Recording of the full event"
        actions={
          <ExternalAction
            href={eventRecordingHref}
            label="Watch recording"
            accessibleLabel="Watch recording of the full event"
          />
        }
      />,
    );
  }
  if (eventRecapText) {
    rows.push(
      <HubRow
        key="event-recap"
        icon={ScrollText}
        title="Event recap"
        description="Summary from the organizers"
        actions={
          <Button
            type="button"
            variant="outline"
            className="ui-touch-target"
            aria-expanded={eventRecapOpen}
            aria-controls="after-event-recap-content"
            onClick={() => setEventRecapOpen((open) => !open)}
          >
            {eventRecapOpen ? 'Hide recap' : 'Read recap'}
          </Button>
        }
        expanded={{
          id: 'after-event-recap-content',
          open: eventRecapOpen,
          content: <SafeMarkdown content={eventRecapText} />,
        }}
      />,
    );
  }
  for (const { item, recordingHref, repoHref } of talkMaterials) {
    const speakerNames = [item.speaker.name, ...(item.co_speakers ?? []).map((cs) => cs.name)].join(', ');
    const slide = item.shared_slide;
    const slideActions: ReactNode = slide ? (
      slide.can_download ? (
        <Button
          type="button"
          variant="outline"
          className="ui-touch-target"
          loading={downloadingSlideId === item.submission_id}
          disabled={downloadingSlideId !== null}
          aria-label={`Download slides for ${item.topic_title}`}
          onClick={() => void handleDownloadSlide(item.submission_id)}
        >
          Download slides
        </Button>
      ) : !user ? (
        <Button asChild variant="outline" className="ui-touch-target">
          <Link to={loginPath(eventPath)}>Sign in to download slides</Link>
        </Button>
      ) : null
    ) : null;
    rows.push(
      <HubRow
        key={item.submission_id}
        icon={Presentation}
        title={item.topic_title}
        description={speakerNames}
        status={
          slide
            ? `${slide.original_filename} · ${formatFileSize(slide.size_bytes)}${
                !slide.can_download && user ? ' · Slides are available to confirmed participants' : ''
              }`
            : null
        }
        actions={
          slideActions || recordingHref || repoHref ? (
            <>
              {slideActions}
              {recordingHref ? (
                <ExternalAction
                  href={recordingHref}
                  label="Watch recording"
                  accessibleLabel={`Watch recording of ${item.topic_title}`}
                />
              ) : null}
              {repoHref ? (
                <ExternalAction
                  href={repoHref}
                  label="View repository"
                  accessibleLabel={`View repository for ${item.topic_title}`}
                />
              ) : null}
            </>
          ) : null
        }
      />,
    );
  }

  return { rows, slideDownloadError };
}
