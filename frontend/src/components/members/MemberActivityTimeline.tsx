import { useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { Link } from 'react-router-dom';
import { Award, Calendar, CheckCircle2, FileText, HandHeart, Mic, Share2 } from 'lucide-react';
import { formatDateRange, formatEventDateTime, formatFileSize } from '../../lib/format';
import { getPublicMemberActivity } from '../../lib/membersApi';
import type { ShareCardPayload } from '../../lib/shareCards';
import type {
  MemberActivityTab,
  MemberAttendanceItemView,
  MemberBadgeItemView,
  MemberCertificateItemView,
  MemberProfileSectionsView,
  MemberProfileSummaryView,
  MemberTalkItemView,
  MemberVolunteerItemView,
} from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState } from '../ui/Feedback';

const ACTIVITY_PAGE_SIZE = 20;

interface TabDefinition {
  key: MemberActivityTab;
  label: string;
  count: number;
}

interface ExtraPagesState {
  attendance: MemberAttendanceItemView[];
  speaking: MemberTalkItemView[];
  volunteering: MemberVolunteerItemView[];
  certificates: MemberCertificateItemView[];
  badges: MemberBadgeItemView[];
  pagesLoaded: Record<MemberActivityTab, number>;
}

function emptyExtraPages(): ExtraPagesState {
  return {
    attendance: [],
    speaking: [],
    volunteering: [],
    certificates: [],
    badges: [],
    pagesLoaded: {
      attendance: 1,
      speaking: 1,
      volunteering: 1,
      certificates: 1,
      badges: 1,
    },
  };
}

export interface MemberActivityTimelineProps {
  memberId: string;
  memberName: string;
  isOwner: boolean;
  summary: MemberProfileSummaryView;
  sections: MemberProfileSectionsView;
  onOpenShareCard?: (payload: ShareCardPayload) => void;
}

export function MemberActivityTimeline({
  memberId,
  memberName,
  isOwner,
  summary,
  sections,
  onOpenShareCard,
}: MemberActivityTimelineProps) {
  const visibleTabs = useMemo<TabDefinition[]>(() => {
    const out: TabDefinition[] = [];
    if (sections.attendance_history !== null) {
      out.push({
        key: 'attendance',
        label: 'Attended',
        count: summary.events_attended_count ?? sections.attendance_history.length,
      });
    }
    if (sections.speaking_history !== null) {
      out.push({
        key: 'speaking',
        label: 'Speaking',
        count: summary.talks_given_count ?? sections.speaking_history.length,
      });
    }
    if (sections.volunteer_history !== null) {
      out.push({
        key: 'volunteering',
        label: 'Volunteering',
        count: summary.volunteers_completed_count ?? sections.volunteer_history.length,
      });
    }
    if (sections.certificates !== null) {
      out.push({
        key: 'certificates',
        label: 'Certificates',
        count: summary.certificates_count ?? sections.certificates.length,
      });
    }
    if (sections.badges !== null) {
      out.push({
        key: 'badges',
        label: 'Badges',
        count: summary.badges_earned_count ?? sections.badges.length,
      });
    }
    return out;
  }, [sections, summary]);

  const initialTab = useMemo<MemberActivityTab | null>(() => {
    if (visibleTabs.length === 0) return null;
    const firstNonEmpty = visibleTabs.find((t) => t.count > 0);
    return (firstNonEmpty ?? visibleTabs[0]).key;
  }, [visibleTabs]);

  const [selectedTab, setSelectedTab] = useState<MemberActivityTab | null>(initialTab);
  const [extraByMember, setExtraByMember] = useState<{
    memberId: string;
    state: ExtraPagesState;
  }>(() => ({ memberId, state: emptyExtraPages() }));
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadMoreError, setLoadMoreError] = useState<string | null>(null);
  const tabRefs = useRef<Partial<Record<MemberActivityTab, HTMLButtonElement | null>>>({});

  const extraState =
    extraByMember.memberId === memberId ? extraByMember.state : emptyExtraPages();

  const attendance = useMemo(
    () => [...(sections.attendance_history ?? []), ...extraState.attendance],
    [sections.attendance_history, extraState.attendance],
  );
  const speaking = useMemo(
    () => [...(sections.speaking_history ?? []), ...extraState.speaking],
    [sections.speaking_history, extraState.speaking],
  );
  const volunteering = useMemo(
    () => [...(sections.volunteer_history ?? []), ...extraState.volunteering],
    [sections.volunteer_history, extraState.volunteering],
  );
  const certificates = useMemo(
    () => [...(sections.certificates ?? []), ...extraState.certificates],
    [sections.certificates, extraState.certificates],
  );
  const badges = useMemo(
    () => [...(sections.badges ?? []), ...extraState.badges],
    [sections.badges, extraState.badges],
  );

  const activeTab =
    selectedTab && visibleTabs.some((t) => t.key === selectedTab) ? selectedTab : initialTab;

  if (visibleTabs.length === 0 || !activeTab) {
    return (
      <Card>
        <EmptyState
          title="Activity sections hidden"
          description="This member has chosen to keep their event activity sections private."
        />
      </Card>
    );
  }

  function handleTabKeyDown(event: KeyboardEvent<HTMLButtonElement>, idx: number) {
    let nextIdx: number | null = null;
    if (event.key === 'ArrowRight') {
      nextIdx = (idx + 1) % visibleTabs.length;
    } else if (event.key === 'ArrowLeft') {
      nextIdx = (idx - 1 + visibleTabs.length) % visibleTabs.length;
    } else if (event.key === 'Home') {
      nextIdx = 0;
    } else if (event.key === 'End') {
      nextIdx = visibleTabs.length - 1;
    }
    if (nextIdx === null) return;
    event.preventDefault();
    const nextTab = visibleTabs[nextIdx].key;
    setSelectedTab(nextTab);
    tabRefs.current[nextTab]?.focus();
  }

  const activeTotal = visibleTabs.find((t) => t.key === activeTab)?.count ?? 0;
  const currentListLen = (() => {
    switch (activeTab) {
      case 'attendance':
        return attendance.length;
      case 'speaking':
        return speaking.length;
      case 'volunteering':
        return volunteering.length;
      case 'certificates':
        return certificates.length;
      case 'badges':
        return badges.length;
    }
  })();
  const hasMore = currentListLen < activeTotal;

  async function handleLoadMore(tab: MemberActivityTab) {
    setLoadingMore(true);
    setLoadMoreError(null);
    const currentForMember =
      extraByMember.memberId === memberId ? extraByMember.state : emptyExtraPages();
    const nextPage = currentForMember.pagesLoaded[tab] + 1;
    try {
      const pageRes = await getPublicMemberActivity(memberId, {
        tab,
        page: nextPage,
        page_size: ACTIVITY_PAGE_SIZE,
      });
      setExtraByMember((prev) => {
        const base = prev.memberId === memberId ? prev.state : emptyExtraPages();
        return {
          memberId,
          state: {
            attendance:
              tab === 'attendance' && pageRes.attendance
                ? [...base.attendance, ...pageRes.attendance]
                : base.attendance,
            speaking:
              tab === 'speaking' && pageRes.speaking
                ? [...base.speaking, ...pageRes.speaking]
                : base.speaking,
            volunteering:
              tab === 'volunteering' && pageRes.volunteering
                ? [...base.volunteering, ...pageRes.volunteering]
                : base.volunteering,
            certificates:
              tab === 'certificates' && pageRes.certificates
                ? [...base.certificates, ...pageRes.certificates]
                : base.certificates,
            badges:
              tab === 'badges' && pageRes.badges
                ? [...base.badges, ...pageRes.badges]
                : base.badges,
            pagesLoaded: {
              ...base.pagesLoaded,
              [tab]: nextPage,
            },
          },
        };
      });
    } catch {
      setLoadMoreError('Could not load additional items. Please try again.');
    } finally {
      setLoadingMore(false);
    }
  }

  return (
    <Card className="flex flex-col gap-5" data-slot="member-activity-timeline">
      <div className="member-tablist" role="tablist" aria-label="Community activity sections">
        {visibleTabs.map((tab, idx) => {
          const selected = tab.key === activeTab;
          return (
            <button
              key={tab.key}
              ref={(el) => {
                tabRefs.current[tab.key] = el;
              }}
              id={`member-tab-${tab.key}`}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls="member-activity-tabpanel"
              tabIndex={selected ? 0 : -1}
              className="member-tab"
              onClick={() => {
                setSelectedTab(tab.key);
                setLoadMoreError(null);
              }}
              onKeyDown={(e) => handleTabKeyDown(e, idx)}
            >
              <span>{tab.label}</span>
              <span className="font-mono text-xs opacity-80">({tab.count})</span>
            </button>
          );
        })}
      </div>

      <div
        id="member-activity-tabpanel"
        role="tabpanel"
        aria-labelledby={`member-tab-${activeTab}`}
        tabIndex={0}
        className="flex flex-col gap-3"
      >
        {activeTab === 'attendance' ? (
          attendance.length === 0 ? (
            <EmptyState title="No completed events attended yet" />
          ) : (
            attendance.map((item) => (
              <div
                key={item.event_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border-hairline p-4"
              >
                <div className="min-w-0 flex-1">
                  <Link
                    to={`/events/${encodeURIComponent(item.event_id)}`}
                    className="font-medium text-text-strong no-underline hover:underline"
                  >
                    {item.event_title}
                  </Link>
                  <p className="mt-1 mb-0 flex items-center gap-1.5 text-xs text-text-muted">
                    <Calendar size={13} aria-hidden="true" />
                    <span>{formatDateRange(item.event_starts_at, item.event_ends_at)}</span>
                  </p>
                </div>
                <Badge tone={item.checked_in ? 'ink' : 'neutral'}>
                  {item.checked_in ? 'Checked in' : 'Registered'}
                </Badge>
              </div>
            ))
          )
        ) : null}

        {activeTab === 'speaking' ? (
          speaking.length === 0 ? (
            <EmptyState title="No public talks yet" />
          ) : (
            speaking.map((talk) => (
              <div
                key={`${talk.submission_id}-${talk.role}`}
                className="flex flex-col gap-2 rounded-lg border border-border-hairline p-4"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-sm font-semibold text-text-strong">
                    <Mic size={14} aria-hidden="true" />
                    <span>{talk.topic_title}</span>
                  </span>
                  <Badge tone={talk.role === 'speaker' ? 'ink' : 'neutral'}>
                    {talk.role === 'speaker' ? 'Speaker' : 'Co-speaker'}
                  </Badge>
                </div>
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-text-muted">
                  <Link
                    to={`/events/${encodeURIComponent(talk.event_id)}`}
                    className="text-text-strong no-underline hover:underline"
                  >
                    {talk.event_title}
                  </Link>
                  <span>{formatDateRange(talk.event_starts_at, talk.event_ends_at)}</span>
                </div>
                {talk.tags.length > 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {talk.tags.map((tag) => (
                      <Badge key={tag} tone="outline">
                        {tag}
                      </Badge>
                    ))}
                  </div>
                ) : null}
                {talk.shared_slide ? (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-surface-muted px-3 py-2 text-xs">
                    <span className="inline-flex items-center gap-1.5 text-text-default">
                      <FileText size={13} aria-hidden="true" />
                      <span>
                        Slides: {talk.shared_slide.original_filename} (
                        {formatFileSize(talk.shared_slide.size_bytes)})
                      </span>
                    </span>
                    <Link
                      to={`/events/${encodeURIComponent(talk.event_id)}`}
                      className="font-medium text-text-strong underline"
                    >
                      {talk.shared_slide.can_download ? 'Open event program' : 'Event details'}
                    </Link>
                  </div>
                ) : null}
              </div>
            ))
          )
        ) : null}

        {activeTab === 'volunteering' ? (
          volunteering.length === 0 ? (
            <EmptyState title="No completed volunteer contributions yet" />
          ) : (
            volunteering.map((vol) => (
              <div
                key={vol.assignment_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border-hairline p-4"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5 text-sm font-semibold text-text-strong">
                    <HandHeart size={14} aria-hidden="true" />
                    <span>{vol.role_title}</span>
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-text-muted">
                    <Link
                      to={`/events/${encodeURIComponent(vol.event_id)}`}
                      className="text-text-strong no-underline hover:underline"
                    >
                      {vol.event_title}
                    </Link>
                    <span>{formatDateRange(vol.event_starts_at, vol.event_ends_at)}</span>
                  </div>
                </div>
                <Badge tone="ink">Completed</Badge>
              </div>
            ))
          )
        ) : null}

        {activeTab === 'certificates' ? (
          certificates.length === 0 ? (
            <EmptyState title="No verified certificates yet" />
          ) : (
            certificates.map((cert) => (
              <div
                key={cert.id}
                className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-border-hairline p-4"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <CheckCircle2 size={14} aria-hidden="true" />
                    <span className="text-sm font-semibold text-text-strong">
                      {cert.event_title}
                    </span>
                    <Badge tone="neutral">
                      {cert.role_kind === 'speaker' ? 'Speaker certificate' : 'Attendee certificate'}
                    </Badge>
                  </div>
                  {cert.topic_title ? (
                    <p className="mt-1 mb-0 text-xs text-text-default">{cert.topic_title}</p>
                  ) : null}
                  <p className="mt-1 mb-0 text-xs text-text-muted">
                    Issued {formatEventDateTime(cert.issued_at)} · Code{' '}
                    <code className="font-mono text-text-strong">{cert.certificate_code}</code>
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <Button asChild variant="secondary" size="sm">
                    <Link to={cert.verify_url}>Verify</Link>
                  </Button>
                  {isOwner && onOpenShareCard ? (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() =>
                        onOpenShareCard(
                          cert.role_kind === 'speaker'
                            ? {
                                type: 'speaker_certificate',
                                certificateCode: cert.certificate_code,
                                recipientName: memberName,
                                eventId: cert.event_id,
                                eventTitle: cert.event_title,
                                topicTitle: cert.topic_title,
                                eventStartsAt: cert.issued_at,
                                eventEndsAt: cert.issued_at,
                                verifyUrl: cert.verify_url,
                              }
                            : {
                                type: 'attendance_certificate',
                                certificateCode: cert.certificate_code,
                                recipientName: memberName,
                                eventId: cert.event_id,
                                eventTitle: cert.event_title,
                                eventStartsAt: cert.issued_at,
                                eventEndsAt: cert.issued_at,
                                verifyUrl: cert.verify_url,
                              },
                        )
                      }
                    >
                      <Share2 size={13} aria-hidden="true" />
                      <span>Share card</span>
                    </Button>
                  ) : null}
                </div>
              </div>
            ))
          )
        ) : null}

        {activeTab === 'badges' ? (
          badges.length === 0 ? (
            <EmptyState title="No badges earned yet" />
          ) : (
            <div className="grid gap-3 sm:grid-cols-2">
              {badges.map((badge) => (
                <div
                  key={badge.id}
                  className="flex flex-col justify-between gap-3 rounded-lg border border-border-hairline p-4"
                >
                  <div>
                    <div className="flex items-start justify-between gap-2">
                      <span className="inline-flex items-center gap-2 text-sm font-semibold text-text-strong">
                        <Award size={15} aria-hidden="true" />
                        <span>{badge.name}</span>
                      </span>
                      <Badge tone="ink">{badge.icon_key}</Badge>
                    </div>
                    <p className="mt-1.5 mb-0 text-xs text-text-muted">{badge.description}</p>
                  </div>
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-text-subtle">
                    <span>Awarded {formatEventDateTime(badge.awarded_at)}</span>
                    {isOwner && onOpenShareCard ? (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() =>
                          onOpenShareCard({
                            type: 'earned_badge',
                            badgeSlug: badge.slug,
                            badgeName: badge.name,
                            badgeDescription: badge.description,
                            iconKey: badge.icon_key,
                            recipientName: memberName,
                            awardedAt: badge.awarded_at,
                            profileUrl: `/members/${encodeURIComponent(memberId)}`,
                          })
                        }
                      >
                        <Share2 size={13} aria-hidden="true" />
                        <span>Share card</span>
                      </Button>
                    ) : null}
                  </div>
                </div>
              ))}
            </div>
          )
        ) : null}

        {loadMoreError ? <Alert tone="destructive">{loadMoreError}</Alert> : null}

        {hasMore ? (
          <div className="pt-2">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              loading={loadingMore}
              onClick={() => {
                void handleLoadMore(activeTab);
              }}
            >
              Load more
            </Button>
          </div>
        ) : null}
      </div>
    </Card>
  );
}
