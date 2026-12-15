import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { MemberActivityTimeline } from '../../components/members/MemberActivityTimeline';
import { MemberProfileHeader } from '../../components/members/MemberProfileHeader';
import { ShareCardDialog } from '../../components/share/ShareCardDialog';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { getPublicMemberProfile } from '../../lib/membersApi';
import type { ShareCardPayload } from '../../lib/shareCards';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { MemberProfileView } from '../../types/api';

export function MemberProfilePage() {
  const { memberId } = useParams<{ memberId: string }>();
  const [profile, setProfile] = useState<MemberProfileView | null>(null);
  const [loading, setLoading] = useState(true);
  const [notFound, setNotFound] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [sharePayload, setSharePayload] = useState<ShareCardPayload | null>(null);
  const profileRef = useRef(profile);
  useEffect(() => {
    profileRef.current = profile;
  }, [profile]);

  const pageTitle = profile
    ? `Member: ${profile.name}`
    : notFound
      ? 'Member profile not found'
      : 'Member profile';
  useDocumentTitle(pageTitle, { fallbackTitle: 'Member profile' });

  const loadProfile = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!memberId) {
        setNotFound(true);
        setLoading(false);
        return;
      }
      const skipSpinner = silent && profileRef.current !== null;
      if (!skipSpinner) {
        setNotFound(false);
        setLoadError(null);
      }
      try {
        const res = await getPublicMemberProfile(memberId, { signal });
        if (signal?.aborted) return;
        setProfile(res);
        setNotFound(false);
        setLoadError(null);
      } catch (err) {
        if (signal?.aborted) return;
        if (err instanceof ApiError && err.status === 404) {
          setNotFound(true);
        } else if (!skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [memberId],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      setLoading(true);
      return loadProfile(controller.signal);
    });
    return () => controller.abort();
  }, [loadProfile]);

  const resolvedMemberId = profile?.id ?? memberId ?? '';

  useEventStream({
    module: 'realtime.community',
    topics: resolvedMemberId ? [`member:${resolvedMemberId}`] : [],
    enabled: Boolean(resolvedMemberId),
    onEvent: () => void loadProfile(undefined, true),
    onResync: () => void loadProfile(undefined, true),
  });

  if (loading) {
    return (
      <div className="mx-auto w-full max-w-(--layout-reading-max)">
        <LoadingState label="Loading member profile…" />
      </div>
    );
  }

  if (notFound) {
    return (
      <div className="mx-auto w-full max-w-(--layout-reading-max)">
        <EmptyState
          title="Member profile not found"
          description="This community member profile may be private or no longer available."
          action={
            <Button asChild variant="secondary" size="sm">
              <Link to="/events">Browse community events</Link>
            </Button>
          }
        />
      </div>
    );
  }

  if (loadError || !profile) {
    return (
      <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-4">
        <Alert
          tone="destructive"
          action={
            <Button
              type="button"
              variant="secondary"
              size="sm"
              onClick={() => {
                void loadProfile();
              }}
            >
              Try again
            </Button>
          }
        >
          {loadError ?? 'Could not load member profile.'}
        </Alert>
      </div>
    );
  }

  return (
    <div className="mx-auto flex w-full max-w-(--layout-reading-max) flex-col gap-6">
      <div>
        <Link
          to="/events"
          className="text-sm text-text-subtle underline underline-offset-4 hover:text-text-strong"
        >
          &larr; Back to events
        </Link>
      </div>

      <MemberProfileHeader profile={profile} />

      <MemberActivityTimeline
        memberId={profile.id}
        memberName={profile.name}
        isOwner={profile.is_owner}
        summary={profile.summary}
        sections={profile.sections}
        onOpenShareCard={(payload) => setSharePayload(payload)}
      />

      <ShareCardDialog
        open={sharePayload !== null}
        onClose={() => setSharePayload(null)}
        payload={sharePayload}
      />
    </div>
  );
}
