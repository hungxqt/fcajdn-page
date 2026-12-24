use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use event_platform::{
    authz::EventStaffRole,
    errors::BatchStateConflict,
    models::chatops_deliveries::ChatopsDeliveryStatus,
    models::chatops_endpoints::{ChatopsProvider, ChatopsThresholdConfig, ChatopsTriggerType},
    models::community_resource_reports::{ResourceReportReason, ResourceReportStatus},
    models::community_resources::{
        CuratedResourceKind, ResourceHealthStatus, ResourceKind, ResourceSourceKind,
        ResourceStatus, SlideAccessTier,
    },
    models::event_announcements::AnnouncementAudience,
    models::event_kiosk_configs::BadgeLayout,
    models::event_polls::{
        PollEligibilityMode, PollKind, PollOptionInput, PollResultsVisibility, PollStatus,
    },
    models::event_prep_tasks::PrepTaskStatus,
    models::event_prep_templates::PrepCategory,
    models::event_volunteer_assignments::{
        VolunteerAssignmentStatus, VolunteerCompletionOutcome, VolunteerReviewDecision,
    },
    models::event_volunteer_roles::VolunteerRoleStatus,
    models::sponsors::{CommunityPartnerTier, EventSponsorTier, SponsorStatus},
    services::name_badges::BadgeRoleKind,
    views::contributions::{
        AdminContributionAccessView, AdminContributionBulkAwardResultView,
        AdminContributionBulkCandidateView, AdminContributionBulkPreviewMemberView,
        AdminContributionBulkPreviewView, AdminContributionBulkTotalsView,
        AdminContributionEntryRefView, AdminContributionEntryView, AdminContributionEventRefView,
        AdminContributionEvidenceUploadView, AdminContributionEvidenceView,
        AdminContributionHolderView, AdminContributionKindTotalView,
        AdminContributionMemberRowView, AdminContributionMemberSummaryView,
        AdminContributionMemberView, AdminContributionNegativeBalanceView,
        AdminContributionOperationRefView, AdminContributionOperationResultView,
        AdminContributionOperationView, AdminContributionQueueItemView, AdminContributionQueueView,
        AdminContributionRescoreFallbackView, AdminContributionRescorePreviewView,
        AdminContributionRescoreResultView, AdminContributionRescoreRowView,
        AdminContributionRuleView, AdminContributionRunView, AdminContributionSourceView,
        AdminContributionUserRefView, AdminFeatureSwitchAuditView, AdminFeatureSwitchRolloutView,
        AdminFeatureSwitchView, AdminFeatureSwitchesView, ContributionAdjustmentsView,
        ContributionBadgeView, ContributionBreakdownItemView, ContributionHistoryEventView,
        ContributionHistoryItemView, ContributionHistoryTopicView, ContributionHistoryView,
        ContributionMemberRefView, ContributionRuleSummaryView, ContributionSummaryView,
        ContributionTrendPointView, ContributionsConfigView, LeaderboardEntryView,
        LeaderboardPeriodView, LeaderboardRangeView, LeaderboardView, LeaderboardViewerView,
    },
    views::{
        accounts::{
            AccountListResponse, AccountMemberView, AccountUserBriefView,
            AdminMultiAccountSettingsView, LogoutAllAccountsResponse, MultiAccountBootstrapView,
            RegroupResponse, RemoveAccountResponse, SwitchAccountResponse,
        },
        admin::{
            AdminAuditActorView, AdminAuditLogView, AdminAuditTargetView,
            AdminEmailOwnershipSettingsView, AdminOpsBackupHealthView, AdminOpsChatopsHealthView,
            AdminOpsEmailHealthView, AdminOpsHealthView, AdminOpsInvariantsHealthView,
            AdminOpsOutboxHealthView, AdminOpsQueueHealthView, AdminOpsStorageCleanupHealthView,
            AdminUserDetailView, AdminUserView, AdminVerifyAccountView,
            ApplicantAttendanceBriefView, EmailOwnershipPolicyAuditView,
            UserAttendanceEventBriefView, UserAttendanceHistoryItemView, UserAttendanceSummaryView,
            UserRegistrationHistoryItemView, VerificationAuditView,
        },
        announcements::{
            AdminAnnouncementView, AnnouncementDeliveryView, ParticipantAnnouncementView,
        },
        attribution::{
            AttributionCampaignRowView, AttributionFunnelRowView, AttributionSummaryView,
            EventAttributionOverviewView, ReferralCodeListResponse, ReferralCodeView,
        },
        auth::{
            AuthBootstrapResponse, CsrfTokenResponse, LinkedOAuthIdentityView,
            LoginOutcomeResponse, LoginResponse, MessageResponse, OAuthStartResponse,
            PasskeyAuthenticationOptionsResponse, PasskeyRegistrationOptionsResponse,
            SecurityMethodsView, SessionRenewResponse, StepUpPasskeyOptionsResponse,
            StepUpProofResponse, StepUpStatusResponse, TotpEnableResponse, TotpSetupResponse,
        },
        certificates::{CertificateOwnerView, CertificatePublicView},
        chatops::{
            ChatopsDeliveryListResponse, ChatopsDeliveryView, ChatopsEndpointListResponse,
            ChatopsEndpointView, ChatopsTestPingResponse, CreateChatopsEndpointRequest,
            UpdateChatopsEndpointRequest,
        },
        check_ins::{
            CheckInActorView, CheckInGuestView, CheckInGuestsResponse, CheckInHistoryItemView,
            CheckInHistoryResponse, CheckInPackEntryView, CheckInPackEventView,
            CheckInPackResponse, CheckInParticipantView, CheckInProgressView, CheckInReceiptView,
            CheckInResponseView, CheckInSummaryView, SyncCheckInItemView, SyncCheckInsResponse,
        },
        common::{CursorListResponse, CursorPageMeta, ListMeta, ListResponse, PageMeta},
        email_suppressions::{
            EmailSuppressionListResponse, EmailSuppressionSummaryView, EmailSuppressionView,
            SuppressionActorView, WebhookIngestResultView,
        },
        event_polls::{
            AdminEventPollOptionView, AdminEventPollView, AdminEventPollsAnalyticsSummaryView,
            AdminEventPollsOverviewView, CastPollVoteParams, CastPollVoteResponseView,
            CreateEventPollParams, EventPollsListView, PollIdentifiedVoterView, PollVotersListView,
            PublicEventPollOptionView, PublicEventPollView, UpdateEventPollParams,
        },
        event_prep::{
            ApplyPrepTemplateRequest, ArchivePrepTemplateRequest, CreatePrepTaskRequest,
            CreatePrepTemplateRequest, EventPrepChecklistResponse, PrepAssigneeOptionView,
            PrepAssigneeRoleLabel, PrepChecklistSummaryView, PrepTaskView, PrepTemplateDetailView,
            PrepTemplateItemInput, PrepTemplateItemView, PrepTemplateListResponse,
            PrepTemplateSummaryView, ReorderPrepTasksRequest, UpdatePrepTaskRequest,
            UpdatePrepTemplateRequest,
        },
        event_staff::{
            AdminEventStaffListResponse, AdminEventStaffSummaryView, AdminEventStaffUserView,
            AdminEventStaffView, StaffActorBriefView, StaffEventSummaryView, StaffLocationView,
        },
        events::{
            AdminEventSummaryView, AdminEventView, EventBannerView, EventSummaryView, EventView,
            LocationView, RegistrationWindowView, SpeakerApplicationWindowView,
            ViewerParticipationView, ViewerRestrictionView, ViewerView,
        },
        feedback::{
            AdminEventFeedbackSummaryView, AdminFeedbackAttendeeBriefView, AdminFeedbackItemView,
            AdminFeedbackSubmissionBriefView, AdminOverallFeedbackStatsView,
            AdminSessionFeedbackStatsView, AnonymizedSpeakerCommentView, FeedbackDistributionView,
            MyEventFeedbackStateView, OwnEventFeedbackView, OwnSessionFeedbackView,
            SpeakerDigestEventMetricsView, SpeakerDigestSessionMetricsView,
            SpeakerDigestTalkContextView, SpeakerOwnFeedbackSummaryView,
        },
        intake_questions::{
            AdminIntakeQuestionView, AdminIntakeQuestionsResponse, ApplicationAnswerView,
            IntakeQuestionView,
        },
        kiosk::{
            BadgeItemView, BadgeRosterResponse, KioskConfigView, KioskEventSummaryView,
            KioskLockResponse, KioskLookupItemView, KioskLookupResponse, UnlockKioskRequest,
            UpsertKioskConfigRequest,
        },
        lab_checklists::{
            AdminEventLabChecklistView, AdminEventLabReadinessView, AdminLabChecklistItemStatView,
            ApplyLabChecklistTemplateRequest, ApplyLabTemplateMode,
            CreateLabChecklistTemplateRequest, EventLabChecklistItemView, EventLabChecklistView,
            LabChecklistCategoryDto, LabChecklistItemInput, LabChecklistTemplateItemView,
            LabChecklistTemplateListResponse, LabChecklistTemplateView,
            ReplaceEventLabChecklistRequest, ToggleLabChecklistProgressRequest,
            UpdateLabChecklistTemplateRequest,
        },
        members::{
            LegacySpeakerImportSuggestionView, MemberActivityTab, MemberAttendanceItemView,
            MemberBadgeItemView, MemberCertificateItemView, MemberLinksView,
            MemberProfessionalInfoView, MemberProfileActivityPageView, MemberProfileSectionsView,
            MemberProfileSettingsView, MemberProfileSummaryView, MemberProfileView,
            MemberProfileVisibilityView, MemberTalkItemView, MemberVisibilityPatchParams,
            MemberVolunteerItemView, UpdateMemberProfileParams,
        },
        networking_directory::{
            DirectoryConsentView, DirectoryFacetsView, DirectoryListResponse, DirectoryMemberView,
            DirectoryProfilePreviewView, DirectoryTagCountView, TagSuggestionView,
            TagSuggestionsResponse,
        },
        notifications::{
            AdminEmailView, EmailEventView, NotificationSummaryView, PreferenceView,
            PreferencesResponse, UnsubscribeView,
        },
        realtime::{
            AdminRealtimeAuditEntryView, AdminRealtimeModuleFlagView, AdminRealtimeSettingsView,
            PublicRealtimeConfigView, RealtimeFlagAuditChangeView,
        },
        registrations::{
            AdminApplicantBrief, AdminApplicationDetailView, AdminRegistrationEventBrief,
            AdminRegistrationView, AdminRegistrationsListResponse, AdminReviewHintsView,
            AttendeeBrief, AttendeeSummaryView, AttendeeView, AttendeesListResponse,
            BatchReviewItemResultView, BatchReviewRegistrationsView, LiftRestrictionResponse,
            MyRegistrationApplicationView, ParticipationRestrictionView, RegistrationEventBrief,
            RegistrationView,
        },
        resources::{
            AdminCuratedResourceView, AdminResourceReportView, CreateCuratedResourceRequest,
            CreateResourceReportRequest, ResolveResourceReportRequest, ResourceEventFacetView,
            ResourceEventRefView, ResourceFacetsView, ResourceKindFacetView,
            ResourceLibraryItemView, ResourceReportReceiptView, ResourceSeriesFacetView,
            ResourceSeriesRefView, ResourceSpeakerRefView, ResourceTagFacetView,
            ResourceTrackResponseView, UpdateCuratedResourceRequest,
        },
        speaker_submissions::{
            AdminSpeakerSubmissionSummaryView, AdminSpeakerSubmissionView, ApplicantView,
            DownloadUrlView, InitUploadView, PublicProgramItemView, PublicProgramSpeakerView,
            ReviewerView, SharedSlideProgramView, SpeakerReviewHintsView, SpeakerSubmissionView,
            SubmissionEventView, SubmissionFileView, UploadTargetView,
        },
        speakers::{
            PublicSpeakerProfileView, SpeakerPortfolioEventView, SpeakerPortfolioTalkView,
            SpeakerPortfolioView,
        },
        sponsors::{
            AdminEventSponsorView, AdminEventSponsorsListResponse, AdminSponsorView,
            AttachEventSponsorRequest, CommunityPartnerView, CommunityPartnersListResponse,
            CreateSponsorRequest, EventSponsorPublicView, EventSponsorsListResponse,
            PublicSponsorView, ReorderEventSponsorItem, ReorderEventSponsorsRequest,
            UpdateEventSponsorRequest, UpdateSponsorRequest,
        },
        tickets::{TicketEventView, TicketParticipantView, TicketView},
        user_notifications::{
            MarkAllNotificationsReadResponse, MarkNotificationReadResponse,
            UserNotificationListResponse, UserNotificationView,
        },
        users::{
            AccountVerificationView, ActiveSessionView, ActiveSessionsListResponse,
            AvatarUploadStatusView, AvatarView, EmailChangeRequestResponse,
            EmailOwnershipConfirmResponse, EmailOwnershipPolicyView, EmailOwnershipView,
            PasskeyView, PasskeysListResponse, PendingEmailChangeView, ProfileView, UserView,
        },
        volunteers::{
            AdminVolunteerAssignmentView, AdminVolunteerRoleView, AdminVolunteerRolesListResponse,
            ApplyVolunteerRequest, BatchCompleteVolunteerAssignmentsRequest,
            BatchVolunteerCompletionResponse, CompleteVolunteerAssignmentRequest,
            CreateVolunteerRoleRequest, MyVolunteerAssignmentView, PublicVolunteerRolesResponse,
            ReviewVolunteerAssignmentRequest, UpdateVolunteerRoleRequest,
            VolunteerApplicantBriefView, VolunteerAssignmentEventBriefView,
            VolunteerAssignmentView, VolunteerRoleView,
        },
    },
};
use ts_rs::{Config, TS};

fn export_dir_from_manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend/src/types/generated")
}

fn export_type<T: TS + 'static>(cfg: &Config, expected_files: &mut BTreeSet<String>) {
    T::export_all(cfg).unwrap_or_else(|e| {
        panic!(
            "failed to export TS binding for {}: {e}",
            std::any::type_name::<T>()
        );
    });
    let rel = T::output_path()
        .unwrap_or_else(|| panic!("{} has no output_path", std::any::type_name::<T>()));
    let file_name = rel
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_else(|| panic!("invalid output_path {rel:?}"))
        .to_string();
    expected_files.insert(file_name);
}

#[test]
fn export_bindings() {
    let out_dir = export_dir_from_manifest();
    fs::create_dir_all(&out_dir).expect("create generated TS directory");

    let cfg = Config::from_env();
    assert_eq!(
        fs::canonicalize(cfg.out_dir()).expect("canonicalize ts-rs export dir"),
        fs::canonicalize(&out_dir).expect("canonicalize manifest generated dir"),
        "TS_RS_EXPORT_DIR must point to frontend/src/types/generated"
    );

    let mut expected_files = BTreeSet::new();

    // views::common
    export_type::<PageMeta>(&cfg, &mut expected_files);
    export_type::<CursorPageMeta>(&cfg, &mut expected_files);
    export_type::<ListMeta>(&cfg, &mut expected_files);
    export_type::<ListResponse<()>>(&cfg, &mut expected_files);
    export_type::<CursorListResponse<()>>(&cfg, &mut expected_files);

    // views::auth
    export_type::<AuthBootstrapResponse>(&cfg, &mut expected_files);
    export_type::<CsrfTokenResponse>(&cfg, &mut expected_files);
    export_type::<LoginResponse>(&cfg, &mut expected_files);
    export_type::<LoginOutcomeResponse>(&cfg, &mut expected_files);
    export_type::<PasskeyRegistrationOptionsResponse>(&cfg, &mut expected_files);
    export_type::<PasskeyAuthenticationOptionsResponse>(&cfg, &mut expected_files);
    export_type::<SessionRenewResponse>(&cfg, &mut expected_files);
    export_type::<TotpSetupResponse>(&cfg, &mut expected_files);
    export_type::<TotpEnableResponse>(&cfg, &mut expected_files);
    export_type::<OAuthStartResponse>(&cfg, &mut expected_files);
    export_type::<LinkedOAuthIdentityView>(&cfg, &mut expected_files);
    export_type::<SecurityMethodsView>(&cfg, &mut expected_files);
    export_type::<StepUpProofResponse>(&cfg, &mut expected_files);
    export_type::<StepUpStatusResponse>(&cfg, &mut expected_files);
    export_type::<StepUpPasskeyOptionsResponse>(&cfg, &mut expected_files);
    export_type::<MessageResponse>(&cfg, &mut expected_files);

    // views::accounts (Multi-account Switch)
    export_type::<AccountUserBriefView>(&cfg, &mut expected_files);
    export_type::<AccountMemberView>(&cfg, &mut expected_files);
    export_type::<AccountListResponse>(&cfg, &mut expected_files);
    export_type::<SwitchAccountResponse>(&cfg, &mut expected_files);
    export_type::<RemoveAccountResponse>(&cfg, &mut expected_files);
    export_type::<LogoutAllAccountsResponse>(&cfg, &mut expected_files);
    export_type::<RegroupResponse>(&cfg, &mut expected_files);
    export_type::<MultiAccountBootstrapView>(&cfg, &mut expected_files);
    export_type::<AdminMultiAccountSettingsView>(&cfg, &mut expected_files);

    // views::users & data_export
    export_type::<AvatarView>(&cfg, &mut expected_files);
    export_type::<EmailOwnershipView>(&cfg, &mut expected_files);
    export_type::<EmailOwnershipConfirmResponse>(&cfg, &mut expected_files);
    export_type::<AccountVerificationView>(&cfg, &mut expected_files);
    export_type::<AvatarUploadStatusView>(&cfg, &mut expected_files);
    export_type::<EmailOwnershipPolicyView>(&cfg, &mut expected_files);
    export_type::<PendingEmailChangeView>(&cfg, &mut expected_files);
    export_type::<ProfileView>(&cfg, &mut expected_files);
    export_type::<UserView>(&cfg, &mut expected_files);
    export_type::<EmailChangeRequestResponse>(&cfg, &mut expected_files);
    export_type::<ActiveSessionView>(&cfg, &mut expected_files);
    export_type::<ActiveSessionsListResponse>(&cfg, &mut expected_files);
    export_type::<PasskeyView>(&cfg, &mut expected_files);
    export_type::<PasskeysListResponse>(&cfg, &mut expected_files);
    export_type::<event_platform::services::data_export::ExportCalendarFeedView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::services::data_export::ExportMemberProfileView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::services::data_export::ExportCommunityContributionsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::services::data_export::ExportNotificationPreferenceView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::services::data_export::PersonalDataExportView>(
        &cfg,
        &mut expected_files,
    );

    // authz
    export_type::<EventStaffRole>(&cfg, &mut expected_files);

    // views::admin
    export_type::<UserAttendanceSummaryView>(&cfg, &mut expected_files);
    export_type::<ApplicantAttendanceBriefView>(&cfg, &mut expected_files);
    export_type::<UserAttendanceEventBriefView>(&cfg, &mut expected_files);
    export_type::<UserAttendanceHistoryItemView>(&cfg, &mut expected_files);
    export_type::<UserRegistrationHistoryItemView>(&cfg, &mut expected_files);
    export_type::<VerificationAuditView>(&cfg, &mut expected_files);
    export_type::<AdminUserView>(&cfg, &mut expected_files);
    export_type::<AdminUserDetailView>(&cfg, &mut expected_files);
    export_type::<AdminVerifyAccountView>(&cfg, &mut expected_files);
    export_type::<EmailOwnershipPolicyAuditView>(&cfg, &mut expected_files);
    export_type::<AdminEmailOwnershipSettingsView>(&cfg, &mut expected_files);
    export_type::<AdminOpsOutboxHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsEmailHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsQueueHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsInvariantsHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsStorageCleanupHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsBackupHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsChatopsHealthView>(&cfg, &mut expected_files);
    export_type::<AdminOpsHealthView>(&cfg, &mut expected_files);
    export_type::<AdminAuditActorView>(&cfg, &mut expected_files);
    export_type::<AdminAuditTargetView>(&cfg, &mut expected_files);
    export_type::<AdminAuditLogView>(&cfg, &mut expected_files);

    // views::events
    export_type::<EventBannerView>(&cfg, &mut expected_files);
    export_type::<LocationView>(&cfg, &mut expected_files);
    export_type::<SpeakerApplicationWindowView>(&cfg, &mut expected_files);
    export_type::<RegistrationWindowView>(&cfg, &mut expected_files);
    export_type::<ViewerParticipationView>(&cfg, &mut expected_files);
    export_type::<ViewerRestrictionView>(&cfg, &mut expected_files);
    export_type::<ViewerView>(&cfg, &mut expected_files);
    export_type::<EventView>(&cfg, &mut expected_files);
    export_type::<EventSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminEventView>(&cfg, &mut expected_files);
    export_type::<AdminEventSummaryView>(&cfg, &mut expected_files);

    // views::intake_questions
    export_type::<IntakeQuestionView>(&cfg, &mut expected_files);
    export_type::<AdminIntakeQuestionView>(&cfg, &mut expected_files);
    export_type::<AdminIntakeQuestionsResponse>(&cfg, &mut expected_files);
    export_type::<ApplicationAnswerView>(&cfg, &mut expected_files);

    // views::announcements (+ AnnouncementAudience enum)
    export_type::<AnnouncementAudience>(&cfg, &mut expected_files);
    export_type::<AnnouncementDeliveryView>(&cfg, &mut expected_files);
    export_type::<AdminAnnouncementView>(&cfg, &mut expected_files);
    export_type::<ParticipantAnnouncementView>(&cfg, &mut expected_files);

    // views::speakers
    export_type::<PublicSpeakerProfileView>(&cfg, &mut expected_files);
    export_type::<SpeakerPortfolioEventView>(&cfg, &mut expected_files);
    export_type::<SpeakerPortfolioTalkView>(&cfg, &mut expected_files);
    export_type::<SpeakerPortfolioView>(&cfg, &mut expected_files);

    // views::notifications
    export_type::<PreferenceView>(&cfg, &mut expected_files);
    export_type::<PreferencesResponse>(&cfg, &mut expected_files);
    export_type::<UnsubscribeView>(&cfg, &mut expected_files);
    export_type::<NotificationSummaryView>(&cfg, &mut expected_files);
    export_type::<EmailEventView>(&cfg, &mut expected_files);
    export_type::<AdminEmailView>(&cfg, &mut expected_files);

    // views::registrations
    export_type::<RegistrationEventBrief>(&cfg, &mut expected_files);
    export_type::<MyRegistrationApplicationView>(&cfg, &mut expected_files);
    export_type::<RegistrationView>(&cfg, &mut expected_files);
    export_type::<AdminApplicationDetailView>(&cfg, &mut expected_files);
    export_type::<AttendeeBrief>(&cfg, &mut expected_files);
    export_type::<AttendeeView>(&cfg, &mut expected_files);
    export_type::<AttendeeSummaryView>(&cfg, &mut expected_files);
    export_type::<AttendeesListResponse>(&cfg, &mut expected_files);
    export_type::<AdminRegistrationsListResponse>(&cfg, &mut expected_files);
    export_type::<BatchReviewItemResultView>(&cfg, &mut expected_files);
    export_type::<BatchReviewRegistrationsView>(&cfg, &mut expected_files);
    export_type::<AdminApplicantBrief>(&cfg, &mut expected_files);
    export_type::<AdminRegistrationEventBrief>(&cfg, &mut expected_files);
    export_type::<AdminReviewHintsView>(&cfg, &mut expected_files);
    export_type::<ParticipationRestrictionView>(&cfg, &mut expected_files);
    export_type::<LiftRestrictionResponse>(&cfg, &mut expected_files);
    export_type::<AdminRegistrationView>(&cfg, &mut expected_files);

    // views::speaker_submissions
    export_type::<SubmissionFileView>(&cfg, &mut expected_files);
    export_type::<UploadTargetView>(&cfg, &mut expected_files);
    export_type::<InitUploadView>(&cfg, &mut expected_files);
    export_type::<DownloadUrlView>(&cfg, &mut expected_files);
    export_type::<SubmissionEventView>(&cfg, &mut expected_files);
    export_type::<SpeakerSubmissionView>(&cfg, &mut expected_files);
    export_type::<ApplicantView>(&cfg, &mut expected_files);
    export_type::<ReviewerView>(&cfg, &mut expected_files);
    export_type::<SpeakerReviewHintsView>(&cfg, &mut expected_files);
    export_type::<AdminSpeakerSubmissionView>(&cfg, &mut expected_files);
    export_type::<AdminSpeakerSubmissionSummaryView>(&cfg, &mut expected_files);
    export_type::<PublicProgramSpeakerView>(&cfg, &mut expected_files);
    export_type::<SharedSlideProgramView>(&cfg, &mut expected_files);
    export_type::<PublicProgramItemView>(&cfg, &mut expected_files);

    // views::tickets
    export_type::<TicketParticipantView>(&cfg, &mut expected_files);
    export_type::<TicketEventView>(&cfg, &mut expected_files);
    export_type::<TicketView>(&cfg, &mut expected_files);

    // views::check_ins
    export_type::<CheckInParticipantView>(&cfg, &mut expected_files);
    export_type::<CheckInActorView>(&cfg, &mut expected_files);
    export_type::<CheckInReceiptView>(&cfg, &mut expected_files);
    export_type::<CheckInResponseView>(&cfg, &mut expected_files);
    export_type::<CheckInGuestView>(&cfg, &mut expected_files);
    export_type::<CheckInGuestsResponse>(&cfg, &mut expected_files);
    export_type::<CheckInHistoryItemView>(&cfg, &mut expected_files);
    export_type::<CheckInSummaryView>(&cfg, &mut expected_files);
    export_type::<CheckInHistoryResponse>(&cfg, &mut expected_files);
    export_type::<CheckInProgressView>(&cfg, &mut expected_files);
    export_type::<CheckInPackEventView>(&cfg, &mut expected_files);
    export_type::<CheckInPackEntryView>(&cfg, &mut expected_files);
    export_type::<CheckInPackResponse>(&cfg, &mut expected_files);
    export_type::<SyncCheckInItemView>(&cfg, &mut expected_files);
    export_type::<SyncCheckInsResponse>(&cfg, &mut expected_files);

    // views::event_staff
    export_type::<AdminEventStaffUserView>(&cfg, &mut expected_files);
    export_type::<StaffActorBriefView>(&cfg, &mut expected_files);
    export_type::<AdminEventStaffView>(&cfg, &mut expected_files);
    export_type::<AdminEventStaffSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminEventStaffListResponse>(&cfg, &mut expected_files);
    export_type::<StaffLocationView>(&cfg, &mut expected_files);
    export_type::<StaffEventSummaryView>(&cfg, &mut expected_files);

    // views::email_suppressions
    export_type::<SuppressionActorView>(&cfg, &mut expected_files);
    export_type::<EmailSuppressionView>(&cfg, &mut expected_files);
    export_type::<EmailSuppressionSummaryView>(&cfg, &mut expected_files);
    export_type::<EmailSuppressionListResponse>(&cfg, &mut expected_files);
    export_type::<WebhookIngestResultView>(&cfg, &mut expected_files);

    // views::user_notifications
    export_type::<UserNotificationView>(&cfg, &mut expected_files);
    export_type::<UserNotificationListResponse>(&cfg, &mut expected_files);
    export_type::<MarkNotificationReadResponse>(&cfg, &mut expected_files);
    export_type::<MarkAllNotificationsReadResponse>(&cfg, &mut expected_files);

    // views::certificates
    export_type::<CertificateOwnerView>(&cfg, &mut expected_files);
    export_type::<CertificatePublicView>(&cfg, &mut expected_files);

    // views::feedback
    export_type::<FeedbackDistributionView>(&cfg, &mut expected_files);
    export_type::<OwnEventFeedbackView>(&cfg, &mut expected_files);
    export_type::<OwnSessionFeedbackView>(&cfg, &mut expected_files);
    export_type::<MyEventFeedbackStateView>(&cfg, &mut expected_files);
    export_type::<AnonymizedSpeakerCommentView>(&cfg, &mut expected_files);
    export_type::<SpeakerDigestTalkContextView>(&cfg, &mut expected_files);
    export_type::<SpeakerDigestSessionMetricsView>(&cfg, &mut expected_files);
    export_type::<SpeakerDigestEventMetricsView>(&cfg, &mut expected_files);
    export_type::<SpeakerOwnFeedbackSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminOverallFeedbackStatsView>(&cfg, &mut expected_files);
    export_type::<AdminSessionFeedbackStatsView>(&cfg, &mut expected_files);
    export_type::<AdminEventFeedbackSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminFeedbackSubmissionBriefView>(&cfg, &mut expected_files);
    export_type::<AdminFeedbackAttendeeBriefView>(&cfg, &mut expected_files);
    export_type::<AdminFeedbackItemView>(&cfg, &mut expected_files);

    // errors
    export_type::<BatchStateConflict>(&cfg, &mut expected_files);

    // Wave 5 Batch B DTOs (`F31`, `F34`, `F36`, `F37`)
    export_type::<event_platform::views::speaker_submissions::CoSpeakerInviteView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::speaker_submissions::MyCoSpeakerInvitationView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_series::EventSeriesSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_series::EventSeriesView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::event_series::EventSeriesListResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_series::EventSeriesDetailView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::notifications::SubscriptionPreferenceView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::notifications::SubscriptionsResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::TopicRequestAuthorView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::TopicRequestMergedTargetView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::TopicRequestTargetEventView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::TopicRequestView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::topic_bank::TopicVoteResponseView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::SimilarTopicView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::topic_bank::SimilarTopicsResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::TopicSpeakerInterestMutationView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::AdminTopicSpeakerInterestView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::AdminTopicSpeakerInterestsResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::topic_bank::MergeTopicResponseView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::calendar_feeds::MyCalendarFeedView>(
        &cfg,
        &mut expected_files,
    );

    // P4-F06 Personalized Event Recommendations
    export_type::<event_platform::views::recommendations::RecommendationMode>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::recommendations::RecommendationReasonKind>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::recommendations::RecommendationReasonView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::recommendations::RecommendedEventItemView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::recommendations::EventRecommendationsResponse>(
        &cfg,
        &mut expected_files,
    );

    // Wave 5 Batch C DTOs (`F32`, `F33`, `F42`, `F43`, `F45`, `F46`, badges, presence, hints)
    export_type::<event_platform::views::event_qa::QuestionAuthorView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::event_qa::QuestionSessionBriefView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_qa::EventQuestionView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::event_qa::EventQuestionListResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_qa::QuestionUpvoteResponseView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::EventOverlapEvent>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::EventOverlapEvents>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::EventOverlapSummary>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::EventOverlapUser>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::EventOverlapResponse>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AnalyticsKpiSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AnalyticsCohortPointView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AnalyticsFunnelView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AnalyticsSeriesPerformanceView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AnalyticsTagPerformanceView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminDistributionBucketView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminTopicHighlightView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminSpeakerAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminVolunteerAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminResourceAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminTopicAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminEngagementAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminAttributionChannelView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminOpsFrictionView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminAnalyticsOverviewView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicImpactHeadlineView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicImpactPeriodPointView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicSpeakerImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicVolunteerImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicResourceImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicTopicImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicSeriesHighlightView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicTagImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::community_impact::PublicCommunityImpactView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminLiveReactionCountView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::admin_analytics::AdminLiveEventAnalyticsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::badges::UserBadgeView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::badges::MyBadgesResponse>(&cfg, &mut expected_files);
    export_type::<event_platform::views::live_interaction::ReactionKindCountView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::live_interaction::RecentReactionItemView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::live_interaction::EventReactionsSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::live_interaction::EventPresenceSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::venue_maps::VenueMapZone>(&cfg, &mut expected_files);
    export_type::<event_platform::views::venue_maps::EventVenueMapView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::recaps::RecapTalkItemView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::recaps::RecapBadgeItemView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::recaps::EventRecapSummary>(&cfg, &mut expected_files);
    export_type::<event_platform::views::recaps::UserEventRecapView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::recaps::MyEventRecapSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::ui_hints::UiHintsResponse>(&cfg, &mut expected_files);
    export_type::<event_platform::models::event_lucky_draw_winners::LuckyDrawWinnerStatus>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::lucky_draw::LuckyDrawPrizeView>(&cfg, &mut expected_files);
    export_type::<event_platform::views::lucky_draw::LuckyDrawWinnerView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::lucky_draw::LuckyDrawOverviewView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::lucky_draw::LuckyDrawRoundResultView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::lucky_draw::ForfeitAndRedrawResultView>(
        &cfg,
        &mut expected_files,
    );

    // Phase 1 Feature P1-F04: RSVP Reconfirmation DTOs
    export_type::<event_platform::services::rsvp_reconfirmation::ReconfirmationAction>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::rsvp_reconfirmation::RsvpReconfirmationInspectView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::rsvp_reconfirmation::RsvpReconfirmationResponseView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::registrations::ReconfirmationCountsView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::EventPhotoAlbumSummaryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::EventPhotoItemView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::EventPhotoGalleryView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::PhotoTakedownRequestView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::AdminEventPhotoView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::AdminEventPhotoAlbumView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::AdminEventPhotosOverviewView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::AdminPhotoTakedownRequestView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::AdminPhotoTakedownListView>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::CreatePhotoTakedownRequest>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::UpdateEventPhotoAlbumRequest>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::UpdateEventPhotoRequest>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::ReorderEventPhotosRequest>(
        &cfg,
        &mut expected_files,
    );
    export_type::<event_platform::views::event_photos::ResolvePhotoTakedownRequest>(
        &cfg,
        &mut expected_files,
    );
    export_type::<DirectoryTagCountView>(&cfg, &mut expected_files);
    export_type::<DirectoryFacetsView>(&cfg, &mut expected_files);
    export_type::<DirectoryMemberView>(&cfg, &mut expected_files);
    export_type::<DirectoryProfilePreviewView>(&cfg, &mut expected_files);
    export_type::<DirectoryConsentView>(&cfg, &mut expected_files);
    export_type::<DirectoryListResponse>(&cfg, &mut expected_files);
    export_type::<TagSuggestionView>(&cfg, &mut expected_files);
    export_type::<TagSuggestionsResponse>(&cfg, &mut expected_files);

    // views::lab_checklists (P2-F03)
    export_type::<LabChecklistCategoryDto>(&cfg, &mut expected_files);
    export_type::<LabChecklistItemInput>(&cfg, &mut expected_files);
    export_type::<ReplaceEventLabChecklistRequest>(&cfg, &mut expected_files);
    export_type::<ApplyLabTemplateMode>(&cfg, &mut expected_files);
    export_type::<ApplyLabChecklistTemplateRequest>(&cfg, &mut expected_files);
    export_type::<ToggleLabChecklistProgressRequest>(&cfg, &mut expected_files);
    export_type::<CreateLabChecklistTemplateRequest>(&cfg, &mut expected_files);
    export_type::<UpdateLabChecklistTemplateRequest>(&cfg, &mut expected_files);
    export_type::<EventLabChecklistItemView>(&cfg, &mut expected_files);
    export_type::<EventLabChecklistView>(&cfg, &mut expected_files);
    export_type::<AdminLabChecklistItemStatView>(&cfg, &mut expected_files);
    export_type::<AdminEventLabReadinessView>(&cfg, &mut expected_files);
    export_type::<AdminEventLabChecklistView>(&cfg, &mut expected_files);
    export_type::<LabChecklistTemplateItemView>(&cfg, &mut expected_files);
    export_type::<LabChecklistTemplateView>(&cfg, &mut expected_files);
    export_type::<LabChecklistTemplateListResponse>(&cfg, &mut expected_files);

    // views::event_polls (P2-F01)
    export_type::<PollKind>(&cfg, &mut expected_files);
    export_type::<PollEligibilityMode>(&cfg, &mut expected_files);
    export_type::<PollResultsVisibility>(&cfg, &mut expected_files);
    export_type::<PollStatus>(&cfg, &mut expected_files);
    export_type::<PollOptionInput>(&cfg, &mut expected_files);
    export_type::<CreateEventPollParams>(&cfg, &mut expected_files);
    export_type::<UpdateEventPollParams>(&cfg, &mut expected_files);
    export_type::<CastPollVoteParams>(&cfg, &mut expected_files);
    export_type::<PublicEventPollOptionView>(&cfg, &mut expected_files);
    export_type::<PublicEventPollView>(&cfg, &mut expected_files);
    export_type::<EventPollsListView>(&cfg, &mut expected_files);
    export_type::<CastPollVoteResponseView>(&cfg, &mut expected_files);
    export_type::<AdminEventPollOptionView>(&cfg, &mut expected_files);
    export_type::<AdminEventPollView>(&cfg, &mut expected_files);
    export_type::<AdminEventPollsAnalyticsSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminEventPollsOverviewView>(&cfg, &mut expected_files);
    export_type::<PollIdentifiedVoterView>(&cfg, &mut expected_files);
    export_type::<PollVotersListView>(&cfg, &mut expected_files);

    // Phase 2 Feature P2-F05: Discovery / Referral Attribution DTOs
    export_type::<AttributionFunnelRowView>(&cfg, &mut expected_files);
    export_type::<AttributionCampaignRowView>(&cfg, &mut expected_files);
    export_type::<AttributionSummaryView>(&cfg, &mut expected_files);
    export_type::<EventAttributionOverviewView>(&cfg, &mut expected_files);
    export_type::<ReferralCodeView>(&cfg, &mut expected_files);
    export_type::<ReferralCodeListResponse>(&cfg, &mut expected_files);

    // Phase 3 Feature P3-F04: Event Prep Checklist DTOs
    export_type::<PrepCategory>(&cfg, &mut expected_files);
    export_type::<PrepTaskStatus>(&cfg, &mut expected_files);
    export_type::<PrepAssigneeRoleLabel>(&cfg, &mut expected_files);
    export_type::<PrepAssigneeOptionView>(&cfg, &mut expected_files);
    export_type::<PrepTemplateItemView>(&cfg, &mut expected_files);
    export_type::<PrepTemplateSummaryView>(&cfg, &mut expected_files);
    export_type::<PrepTemplateDetailView>(&cfg, &mut expected_files);
    export_type::<PrepTemplateListResponse>(&cfg, &mut expected_files);
    export_type::<PrepTaskView>(&cfg, &mut expected_files);
    export_type::<PrepChecklistSummaryView>(&cfg, &mut expected_files);
    export_type::<EventPrepChecklistResponse>(&cfg, &mut expected_files);
    export_type::<PrepTemplateItemInput>(&cfg, &mut expected_files);
    export_type::<CreatePrepTemplateRequest>(&cfg, &mut expected_files);
    export_type::<UpdatePrepTemplateRequest>(&cfg, &mut expected_files);
    export_type::<ArchivePrepTemplateRequest>(&cfg, &mut expected_files);
    export_type::<ApplyPrepTemplateRequest>(&cfg, &mut expected_files);
    export_type::<CreatePrepTaskRequest>(&cfg, &mut expected_files);
    export_type::<UpdatePrepTaskRequest>(&cfg, &mut expected_files);
    export_type::<ReorderPrepTasksRequest>(&cfg, &mut expected_files);

    // Phase 3 Feature P3-F01: Sponsors & Partners Management DTOs
    export_type::<SponsorStatus>(&cfg, &mut expected_files);
    export_type::<CommunityPartnerTier>(&cfg, &mut expected_files);
    export_type::<EventSponsorTier>(&cfg, &mut expected_files);
    export_type::<PublicSponsorView>(&cfg, &mut expected_files);
    export_type::<CommunityPartnerView>(&cfg, &mut expected_files);
    export_type::<CommunityPartnersListResponse>(&cfg, &mut expected_files);
    export_type::<EventSponsorPublicView>(&cfg, &mut expected_files);
    export_type::<EventSponsorsListResponse>(&cfg, &mut expected_files);
    export_type::<AdminSponsorView>(&cfg, &mut expected_files);
    export_type::<AdminEventSponsorView>(&cfg, &mut expected_files);
    export_type::<AdminEventSponsorsListResponse>(&cfg, &mut expected_files);
    export_type::<CreateSponsorRequest>(&cfg, &mut expected_files);
    export_type::<UpdateSponsorRequest>(&cfg, &mut expected_files);
    export_type::<AttachEventSponsorRequest>(&cfg, &mut expected_files);
    export_type::<UpdateEventSponsorRequest>(&cfg, &mut expected_files);
    export_type::<ReorderEventSponsorItem>(&cfg, &mut expected_files);
    export_type::<ReorderEventSponsorsRequest>(&cfg, &mut expected_files);

    // Phase 3 Feature P3-F02: Kiosk Mode & Name Badge Export DTOs
    export_type::<BadgeLayout>(&cfg, &mut expected_files);
    export_type::<BadgeRoleKind>(&cfg, &mut expected_files);
    export_type::<KioskEventSummaryView>(&cfg, &mut expected_files);
    export_type::<KioskConfigView>(&cfg, &mut expected_files);
    export_type::<UpsertKioskConfigRequest>(&cfg, &mut expected_files);
    export_type::<KioskLockResponse>(&cfg, &mut expected_files);
    export_type::<UnlockKioskRequest>(&cfg, &mut expected_files);
    export_type::<KioskLookupItemView>(&cfg, &mut expected_files);
    export_type::<KioskLookupResponse>(&cfg, &mut expected_files);
    export_type::<BadgeItemView>(&cfg, &mut expected_files);
    export_type::<BadgeRosterResponse>(&cfg, &mut expected_files);

    // Phase 3 Feature P3-F03: Organizer ChatOps Webhooks DTOs
    export_type::<ChatopsProvider>(&cfg, &mut expected_files);
    export_type::<ChatopsTriggerType>(&cfg, &mut expected_files);
    export_type::<ChatopsDeliveryStatus>(&cfg, &mut expected_files);
    export_type::<ChatopsThresholdConfig>(&cfg, &mut expected_files);
    export_type::<CreateChatopsEndpointRequest>(&cfg, &mut expected_files);
    export_type::<UpdateChatopsEndpointRequest>(&cfg, &mut expected_files);
    export_type::<ChatopsEndpointView>(&cfg, &mut expected_files);
    export_type::<ChatopsEndpointListResponse>(&cfg, &mut expected_files);
    export_type::<ChatopsDeliveryView>(&cfg, &mut expected_files);
    export_type::<ChatopsDeliveryListResponse>(&cfg, &mut expected_files);
    export_type::<ChatopsTestPingResponse>(&cfg, &mut expected_files);

    // Phase 4 Feature P4-F04: Volunteer Management DTOs
    export_type::<VolunteerRoleStatus>(&cfg, &mut expected_files);
    export_type::<VolunteerAssignmentStatus>(&cfg, &mut expected_files);
    export_type::<VolunteerReviewDecision>(&cfg, &mut expected_files);
    export_type::<VolunteerCompletionOutcome>(&cfg, &mut expected_files);
    export_type::<VolunteerRoleView>(&cfg, &mut expected_files);
    export_type::<AdminVolunteerRoleView>(&cfg, &mut expected_files);
    export_type::<VolunteerApplicantBriefView>(&cfg, &mut expected_files);
    export_type::<VolunteerAssignmentEventBriefView>(&cfg, &mut expected_files);
    export_type::<VolunteerAssignmentView>(&cfg, &mut expected_files);
    export_type::<MyVolunteerAssignmentView>(&cfg, &mut expected_files);
    export_type::<AdminVolunteerAssignmentView>(&cfg, &mut expected_files);
    export_type::<PublicVolunteerRolesResponse>(&cfg, &mut expected_files);
    export_type::<AdminVolunteerRolesListResponse>(&cfg, &mut expected_files);
    export_type::<BatchVolunteerCompletionResponse>(&cfg, &mut expected_files);
    export_type::<CreateVolunteerRoleRequest>(&cfg, &mut expected_files);
    export_type::<UpdateVolunteerRoleRequest>(&cfg, &mut expected_files);
    export_type::<ApplyVolunteerRequest>(&cfg, &mut expected_files);
    export_type::<ReviewVolunteerAssignmentRequest>(&cfg, &mut expected_files);
    export_type::<CompleteVolunteerAssignmentRequest>(&cfg, &mut expected_files);
    export_type::<BatchCompleteVolunteerAssignmentsRequest>(&cfg, &mut expected_files);

    // Phase 4 Feature P4-F02: Community Resource Library DTOs
    export_type::<ResourceSourceKind>(&cfg, &mut expected_files);
    export_type::<ResourceKind>(&cfg, &mut expected_files);
    export_type::<CuratedResourceKind>(&cfg, &mut expected_files);
    export_type::<ResourceStatus>(&cfg, &mut expected_files);
    export_type::<ResourceHealthStatus>(&cfg, &mut expected_files);
    export_type::<SlideAccessTier>(&cfg, &mut expected_files);
    export_type::<ResourceReportReason>(&cfg, &mut expected_files);
    export_type::<ResourceReportStatus>(&cfg, &mut expected_files);
    export_type::<ResourceEventRefView>(&cfg, &mut expected_files);
    export_type::<ResourceSeriesRefView>(&cfg, &mut expected_files);
    export_type::<ResourceSpeakerRefView>(&cfg, &mut expected_files);
    export_type::<ResourceLibraryItemView>(&cfg, &mut expected_files);
    export_type::<ResourceKindFacetView>(&cfg, &mut expected_files);
    export_type::<ResourceTagFacetView>(&cfg, &mut expected_files);
    export_type::<ResourceSeriesFacetView>(&cfg, &mut expected_files);
    export_type::<ResourceEventFacetView>(&cfg, &mut expected_files);
    export_type::<ResourceFacetsView>(&cfg, &mut expected_files);
    export_type::<ResourceTrackResponseView>(&cfg, &mut expected_files);
    export_type::<CreateResourceReportRequest>(&cfg, &mut expected_files);
    export_type::<ResourceReportReceiptView>(&cfg, &mut expected_files);
    export_type::<CreateCuratedResourceRequest>(&cfg, &mut expected_files);
    export_type::<UpdateCuratedResourceRequest>(&cfg, &mut expected_files);
    export_type::<AdminCuratedResourceView>(&cfg, &mut expected_files);
    export_type::<AdminResourceReportView>(&cfg, &mut expected_files);
    export_type::<ResolveResourceReportRequest>(&cfg, &mut expected_files);

    // Phase 4 Feature P4-F01: Community Membership Profile DTOs
    export_type::<MemberProfileVisibilityView>(&cfg, &mut expected_files);
    export_type::<LegacySpeakerImportSuggestionView>(&cfg, &mut expected_files);
    export_type::<MemberProfileSettingsView>(&cfg, &mut expected_files);
    export_type::<MemberVisibilityPatchParams>(&cfg, &mut expected_files);
    export_type::<UpdateMemberProfileParams>(&cfg, &mut expected_files);
    export_type::<MemberProfessionalInfoView>(&cfg, &mut expected_files);
    export_type::<MemberLinksView>(&cfg, &mut expected_files);
    export_type::<MemberProfileSummaryView>(&cfg, &mut expected_files);
    export_type::<MemberAttendanceItemView>(&cfg, &mut expected_files);
    export_type::<MemberTalkItemView>(&cfg, &mut expected_files);
    export_type::<MemberVolunteerItemView>(&cfg, &mut expected_files);
    export_type::<MemberCertificateItemView>(&cfg, &mut expected_files);
    export_type::<MemberBadgeItemView>(&cfg, &mut expected_files);
    export_type::<MemberProfileSectionsView>(&cfg, &mut expected_files);
    export_type::<MemberProfileView>(&cfg, &mut expected_files);
    export_type::<MemberActivityTab>(&cfg, &mut expected_files);
    export_type::<MemberProfileActivityPageView>(&cfg, &mut expected_files);

    // views::realtime
    export_type::<PublicRealtimeConfigView>(&cfg, &mut expected_files);
    export_type::<AdminRealtimeModuleFlagView>(&cfg, &mut expected_files);
    export_type::<RealtimeFlagAuditChangeView>(&cfg, &mut expected_files);
    export_type::<AdminRealtimeAuditEntryView>(&cfg, &mut expected_files);
    export_type::<AdminRealtimeSettingsView>(&cfg, &mut expected_files);

    // views::contributions
    export_type::<AdminContributionAccessView>(&cfg, &mut expected_files);
    export_type::<AdminContributionUserRefView>(&cfg, &mut expected_files);
    export_type::<AdminContributionEventRefView>(&cfg, &mut expected_files);
    export_type::<AdminContributionHolderView>(&cfg, &mut expected_files);
    export_type::<AdminContributionMemberRowView>(&cfg, &mut expected_files);
    export_type::<AdminContributionKindTotalView>(&cfg, &mut expected_files);
    export_type::<AdminContributionMemberView>(&cfg, &mut expected_files);
    export_type::<AdminContributionMemberSummaryView>(&cfg, &mut expected_files);
    export_type::<AdminContributionEvidenceView>(&cfg, &mut expected_files);
    export_type::<AdminContributionOperationRefView>(&cfg, &mut expected_files);
    export_type::<AdminContributionEntryView>(&cfg, &mut expected_files);
    export_type::<AdminContributionSourceView>(&cfg, &mut expected_files);
    export_type::<AdminContributionNegativeBalanceView>(&cfg, &mut expected_files);
    export_type::<AdminContributionOperationView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRunView>(&cfg, &mut expected_files);
    export_type::<AdminContributionQueueItemView>(&cfg, &mut expected_files);
    export_type::<AdminContributionQueueView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRuleView>(&cfg, &mut expected_files);
    export_type::<AdminContributionEntryRefView>(&cfg, &mut expected_files);
    export_type::<AdminContributionOperationResultView>(&cfg, &mut expected_files);
    export_type::<AdminContributionBulkCandidateView>(&cfg, &mut expected_files);
    export_type::<AdminContributionBulkPreviewMemberView>(&cfg, &mut expected_files);
    export_type::<AdminContributionBulkTotalsView>(&cfg, &mut expected_files);
    export_type::<AdminContributionBulkPreviewView>(&cfg, &mut expected_files);
    export_type::<AdminContributionBulkAwardResultView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRescoreRowView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRescoreFallbackView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRescorePreviewView>(&cfg, &mut expected_files);
    export_type::<AdminContributionRescoreResultView>(&cfg, &mut expected_files);
    export_type::<AdminContributionEvidenceUploadView>(&cfg, &mut expected_files);
    export_type::<AdminFeatureSwitchRolloutView>(&cfg, &mut expected_files);
    export_type::<AdminFeatureSwitchView>(&cfg, &mut expected_files);
    export_type::<AdminFeatureSwitchAuditView>(&cfg, &mut expected_files);
    export_type::<AdminFeatureSwitchesView>(&cfg, &mut expected_files);
    export_type::<ContributionMemberRefView>(&cfg, &mut expected_files);
    export_type::<ContributionRuleSummaryView>(&cfg, &mut expected_files);
    export_type::<ContributionsConfigView>(&cfg, &mut expected_files);
    export_type::<LeaderboardPeriodView>(&cfg, &mut expected_files);
    export_type::<LeaderboardEntryView>(&cfg, &mut expected_files);
    export_type::<LeaderboardRangeView>(&cfg, &mut expected_files);
    export_type::<LeaderboardViewerView>(&cfg, &mut expected_files);
    export_type::<LeaderboardView>(&cfg, &mut expected_files);
    export_type::<ContributionBadgeView>(&cfg, &mut expected_files);
    export_type::<ContributionBreakdownItemView>(&cfg, &mut expected_files);
    export_type::<ContributionAdjustmentsView>(&cfg, &mut expected_files);
    export_type::<ContributionTrendPointView>(&cfg, &mut expected_files);
    export_type::<ContributionSummaryView>(&cfg, &mut expected_files);
    export_type::<ContributionHistoryEventView>(&cfg, &mut expected_files);
    export_type::<ContributionHistoryTopicView>(&cfg, &mut expected_files);
    export_type::<ContributionHistoryItemView>(&cfg, &mut expected_files);
    export_type::<ContributionHistoryView>(&cfg, &mut expected_files);

    // Normalize line endings to LF across all generated files and forbid `bigint`
    let mut actual_files = BTreeSet::new();
    for entry in fs::read_dir(&out_dir).expect("read generated dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .expect("utf-8 filename")
            .to_string();
        if name == "index.ts" {
            continue;
        }
        assert!(
            name.ends_with(".ts"),
            "unexpected non-.ts file in generated dir: {name}"
        );
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
        assert!(
            !raw.contains("bigint"),
            "generated TypeScript contract {} must not contain `bigint`:\n{raw}",
            path.display()
        );
        let lf = raw.replace("\r\n", "\n");
        if lf != raw {
            fs::write(&path, lf.as_bytes())
                .unwrap_or_else(|e| panic!("failed writing LF {}: {e}", path.display()));
        }
        actual_files.insert(name);
    }

    assert_eq!(
        actual_files, expected_files,
        "generated TS files on disk must match exact live Rust view set (remove stale/orphan .ts files)"
    );

    // Emit deterministic barrel index.ts
    let mut index_content =
        String::from("// Auto-generated by tests/ts_bindings.rs â€” do not edit manually.\n");
    for file_name in &expected_files {
        let stem = file_name.trim_end_matches(".ts");
        index_content.push_str(&format!("export type {{ {stem} }} from './{stem}';\n"));
    }
    let index_path = out_dir.join("index.ts");
    let existing_index = fs::read_to_string(&index_path).ok();
    if existing_index.as_deref() != Some(index_content.as_str()) {
        fs::write(&index_path, index_content.as_bytes()).expect("write generated index.ts");
    }

    // Contract assertions for verified drift fixes & security/privacy boundaries
    let read_gen = |name: &str| -> String {
        fs::read_to_string(out_dir.join(name))
            .unwrap_or_else(|e| panic!("missing generated {name}: {e}"))
    };

    let admin_email = read_gen("AdminEmailView.ts");
    assert!(admin_email.contains("event: EmailEventView | null"));
    assert!(admin_email.contains("last_error_code: string | null"));
    assert!(admin_email.contains("failed_at: string | null"));
    assert!(!admin_email.contains("event_id"));
    assert!(!admin_email.contains("user_id"));
    assert!(!admin_email.contains("next_retry_at"));

    let notif_summary = read_gen("NotificationSummaryView.ts");
    assert!(notif_summary.contains("fanout_cursor: number | null"));
    assert!(notif_summary.contains("fanout_upper_bound: number | null"));

    let admin_ev_summary = read_gen("AdminEventSummaryView.ts");
    assert!(admin_ev_summary.contains("venue_capacity_limit: number"));
    assert!(admin_ev_summary.contains("pending_application_count: number"));

    let admin_ev = read_gen("AdminEventView.ts");
    assert!(admin_ev.contains("venue_capacity_limit: number"));
    assert!(admin_ev.contains("pending_application_count: number"));

    let pub_ev_summary = read_gen("EventSummaryView.ts");
    assert!(!pub_ev_summary.contains("pending_application_count"));
    assert!(!pub_ev_summary.contains("venue_capacity_limit"));

    let pub_ev = read_gen("EventView.ts");
    assert!(!pub_ev.contains("pending_application_count"));
    assert!(!pub_ev.contains("venue_capacity_limit"));
    assert!(!pub_ev.contains("rsvp_reconfirmation_auto_release_enabled"));

    let rsvp_inspect = read_gen("RsvpReconfirmationInspectView.ts");
    assert!(!rsvp_inspect.contains("email"));
    assert!(!rsvp_inspect.contains("user_id"));
    assert!(!rsvp_inspect.contains("online_url"));

    let user_view = read_gen("UserView.ts");
    assert!(user_view.contains("profile: ProfileView"));
    assert!(user_view.contains("personalization_enabled: boolean"));

    let download_url = read_gen("DownloadUrlView.ts");
    assert!(download_url.contains("url: string"));
    assert!(download_url.contains("download_url: string"));
    assert!(download_url.contains("expires_at: string"));

    let attendee_brief = read_gen("AttendeeBrief.ts");
    assert!(attendee_brief.contains("email: string | null"));

    let spk_digest = read_gen("SpeakerOwnFeedbackSummaryView.ts");
    assert!(spk_digest.contains("viewer_role: 'speaker' | 'co_speaker'"));
    assert!(spk_digest.contains("talk_context: SpeakerDigestTalkContextView"));
    assert!(spk_digest.contains("session_metrics: SpeakerDigestSessionMetricsView"));
    assert!(spk_digest.contains("event_metrics: SpeakerDigestEventMetricsView"));
    assert!(!spk_digest.contains("created_at"));
    assert!(!spk_digest.contains("user_id"));

    let dir_member = read_gen("DirectoryMemberView.ts");
    assert!(!dir_member.contains("email"));
    assert!(!dir_member.contains("facebook_url"));
    assert!(!dir_member.contains("website_url"));
    assert!(!dir_member.contains("school_name"));
    assert!(!dir_member.contains("checked_in_at"));
    assert!(!dir_member.contains("registration_id"));

    let poll_voter = read_gen("PollIdentifiedVoterView.ts");
    assert!(!poll_voter.contains("email"));

    let public_poll_opt = read_gen("PublicEventPollOptionView.ts");
    assert!(public_poll_opt.contains("is_correct: boolean | null"));
    assert!(public_poll_opt.contains("vote_count: number | null"));

    let live_analytics = read_gen("AdminLiveEventAnalyticsView.ts");
    assert!(live_analytics.contains("open_polls_count: number"));
    assert!(live_analytics.contains("total_polls_count: number"));
    assert!(live_analytics.contains("unique_poll_voters_count: number"));

    let overview_view = read_gen("AdminAnalyticsOverviewView.ts");
    assert!(overview_view.contains("attribution_summary: AttributionSummaryView"));
    assert!(overview_view.contains("granularity: string"));
    assert!(overview_view.contains("ops_friction: AdminOpsFrictionView"));
    assert!(overview_view.contains("speakers: AdminSpeakerAnalyticsView"));
    assert!(overview_view.contains("volunteers: AdminVolunteerAnalyticsView"));

    let public_impact_view = read_gen("PublicCommunityImpactView.ts");
    assert!(public_impact_view.contains("headline: PublicImpactHeadlineView"));
    assert!(public_impact_view.contains("timeline: Array<PublicImpactPeriodPointView>"));
    assert!(!public_impact_view.contains("no_show"));
    assert!(!public_impact_view.contains("attribution"));
    assert!(!public_impact_view.contains("pending_applications"));
    assert!(!public_impact_view.contains("draft_events"));

    let public_headline = read_gen("PublicImpactHeadlineView.ts");
    assert!(!public_headline.contains("no_show"));
    assert!(!public_headline.contains("email"));
    assert!(!public_headline.contains("tracked_conversion"));

    let export_view = read_gen("PersonalDataExportView.ts");
    assert!(export_view.contains("attributions: Array<Record<string, unknown>>"));
    assert!(export_view.contains("volunteer_assignments: Array<Record<string, unknown>>"));
    assert!(export_view.contains("calendar_feed: ExportCalendarFeedView | null"));
    assert!(export_view.contains("personalization_enabled: boolean"));

    let rec_response = read_gen("EventRecommendationsResponse.ts");
    assert!(rec_response.contains("mode: RecommendationMode"));
    assert!(rec_response.contains("personalization_enabled: boolean"));
    assert!(rec_response.contains("has_profile_interests: boolean"));
    let rec_item = read_gen("RecommendedEventItemView.ts");
    assert!(rec_item.contains("reasons: Array<RecommendationReasonView>"));
    assert!(!rec_item.contains("score:"));

    let vol_applicant = read_gen("VolunteerApplicantBriefView.ts");
    let vol_applicant_def = vol_applicant
        .lines()
        .find(|line| line.starts_with("export type "))
        .expect("VolunteerApplicantBriefView export");
    assert!(!vol_applicant_def.contains("email"));
    assert!(!vol_applicant_def.contains("user_id"));

    let admin_vol_assignment = read_gen("AdminVolunteerAssignmentView.ts");
    assert!(!admin_vol_assignment.contains("email"));
    assert!(!admin_vol_assignment.contains("reviewer_user_id"));

    let export_cal = read_gen("ExportCalendarFeedView.ts");
    assert!(!export_cal.contains("token_hash"));
    assert!(!export_cal.contains("feed_url"));

    let my_cal = read_gen("MyCalendarFeedView.ts");
    assert!(my_cal.contains("revoked_at: string | null"));
    assert!(my_cal.contains("include_volunteer_shifts: boolean"));
    assert!(my_cal.contains("reminder_minutes: number | null"));

    let auth_boot = read_gen("AuthBootstrapResponse.ts");
    assert!(auth_boot.contains("kiosk_locked_event_id: string | null"));
    assert!(auth_boot.contains("multi_account: MultiAccountBootstrapView"));
    assert!(auth_boot.contains("session_expires_in?: number"));

    // MA-T4-03: the account list carries no session id, token, IP or device data.
    let account_member = read_gen("AccountMemberView.ts");
    let account_member_def = account_member
        .lines()
        .find(|line| line.starts_with("export type "))
        .expect("AccountMemberView export");
    for forbidden in [
        "session_id",
        "session_pid",
        "token",
        "ip_hash",
        "device_label",
    ] {
        assert!(
            !account_member_def.contains(forbidden),
            "{forbidden} in AccountMemberView"
        );
    }
    let multi_boot = read_gen("MultiAccountBootstrapView.ts");
    assert!(multi_boot.contains("account_count?: number"));
    assert!(multi_boot.contains("out_of_sync?: boolean"));

    let pack_entry = read_gen("CheckInPackEntryView.ts");
    assert!(pack_entry.contains("masked_email: string"));
    assert!(pack_entry.contains("affiliation: string | null"));
    assert!(!pack_entry.contains("ticket_code:"));

    let kiosk_cfg = read_gen("KioskConfigView.ts");
    assert!(!kiosk_cfg.contains("exit_pin_hash"));

    let kiosk_lookup = read_gen("KioskLookupItemView.ts");
    assert!(!kiosk_lookup.contains("user_id"));
    assert!(!kiosk_lookup.contains("ticket_code"));

    let member_view = read_gen("MemberProfileView.ts");
    assert!(member_view.contains("summary: MemberProfileSummaryView"));
    assert!(member_view.contains("sections: MemberProfileSectionsView"));
    assert!(!member_view.contains("email"));
    assert!(!member_view.contains("facebook_url"));
    assert!(!member_view.contains("school_name"));
    assert!(!member_view.contains("pending_email"));
    assert!(!member_view.contains("api_key"));

    let member_summary = read_gen("MemberProfileSummaryView.ts");
    assert!(member_summary.contains("events_attended_count: number | null"));
    assert!(member_summary.contains("badges_earned_count: number | null"));

    let export_member = read_gen("ExportMemberProfileView.ts");
    assert!(export_member.contains("public_profile_enabled: boolean"));
    assert!(export_view.contains("member_profile: ExportMemberProfileView"));
    assert!(export_view.contains("community_contributions: ExportCommunityContributionsView"));
    let export_contrib = read_gen("ExportCommunityContributionsView.ts");
    assert!(export_contrib.contains("leaderboard_opt_in: boolean"));
    assert!(!export_contrib.contains("internal_reason"));

    let member_settings = read_gen("MemberProfileSettingsView.ts");
    assert!(member_settings.contains("leaderboard_opt_in: boolean"));
    assert!(member_settings.contains("leaderboard_available: boolean"));
    let member_patch = read_gen("UpdateMemberProfileParams.ts");
    assert!(member_patch.contains("leaderboard_opt_in?: boolean"));

    let speaker_portfolio = read_gen("SpeakerPortfolioView.ts");
    assert!(speaker_portfolio.contains("public_member_profile_url: string | null"));

    // Public contribution views (ADR-057, design 4.10, AC 22): no internal fields.
    for name in [
        "ContributionMemberRefView.ts",
        "ContributionRuleSummaryView.ts",
        "ContributionsConfigView.ts",
        "LeaderboardPeriodView.ts",
        "LeaderboardEntryView.ts",
        "LeaderboardRangeView.ts",
        "LeaderboardViewerView.ts",
        "LeaderboardView.ts",
        "ContributionBadgeView.ts",
        "ContributionBreakdownItemView.ts",
        "ContributionAdjustmentsView.ts",
        "ContributionTrendPointView.ts",
        "ContributionSummaryView.ts",
        "ContributionHistoryEventView.ts",
        "ContributionHistoryTopicView.ts",
        "ContributionHistoryItemView.ts",
        "ContributionHistoryView.ts",
    ] {
        let public_view = read_gen(name);
        for forbidden in [
            "internal_reason",
            "evidence",
            "operation",
            "actor",
            "email",
            "system_reason",
        ] {
            assert!(
                !public_view.contains(forbidden),
                "public view {name} must not carry `{forbidden}`:\n{public_view}"
            );
        }
    }
    assert!(read_gen("ContributionSummaryView.ts").contains("all_time_rank: number | null"));
    assert!(!read_gen("ContributionSummaryView.ts").contains("as_of:"));
    assert!(read_gen("ContributionHistoryItemView.ts").contains("replaces_earlier_entry: boolean"));
    assert!(read_gen("LeaderboardView.ts").contains("snapshot_expired: boolean"));
    let replacement = event_platform::views::contributions::ContributionHistoryItemView {
        id: uuid::Uuid::nil(),
        contributed_on: "2026-01-07".into(),
        kind: "special_contribution".into(),
        label: "Special contribution".into(),
        points: 35,
        status: "counted".into(),
        reversed_on: None,
        replaces_earlier_entry: false,
        description: None,
        event: None,
        topic: None,
    };
    let serialized = serde_json::to_value(&replacement).unwrap();
    assert_eq!(serialized["replaces_earlier_entry"], false);
    let keys: Vec<&String> = serialized.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 11);

    let _ = out_dir;
}
