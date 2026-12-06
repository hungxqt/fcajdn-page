import { ACCOUNT_PATHS, LEGACY_ACCOUNT_PATH, resolveAccountLocation } from './lib/redirect';
import { lazy, Suspense, useEffect } from 'react';
import {
  Navigate,
  Outlet,
  useLocation,
  useRoutes,
  type RouteObject,
} from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { AppShell } from './components/layout/AppShell';
import { NavigationScroll } from './components/layout/NavigationScroll';
import {
  GuestOnly,
  RequireAdmin,
  RequireAuth,
  RequireEventStaffOrAdmin,
} from './components/layout/Guards';
import { RouteErrorBoundary } from './components/layout/RouteErrorBoundary';
import { Toaster } from './components/ui/shadcn/sonner';
import { TooltipProvider } from './components/ui/shadcn/tooltip';
import { clearChunkReloadMarker, lazyNamed } from './lib/lazyRoute';

const HomePage = lazyNamed(() => import('./pages/public/HomePage'), 'HomePage');
const EventsDiscoveryPage = lazyNamed(
  () => import('./pages/public/EventsDiscoveryPage'),
  'EventsDiscoveryPage',
);
const EventDetailPage = lazyNamed(
  () => import('./pages/public/EventDetailPage'),
  'EventDetailPage',
);
const EventDirectoryPage = lazyNamed(
  () => import('./pages/events/EventDirectoryPage'),
  'EventDirectoryPage',
);
const SpeakerPortfolioPage = lazyNamed(
  () => import('./pages/public/SpeakerPortfolioPage'),
  'SpeakerPortfolioPage',
);
const MemberProfilePage = lazyNamed(
  () => import('./pages/public/MemberProfilePage'),
  'MemberProfilePage',
);
const SeriesDirectoryPage = lazyNamed(
  () => import('./pages/public/SeriesDirectoryPage'),
  'SeriesDirectoryPage',
);
const SeriesDetailPage = lazyNamed(
  () => import('./pages/public/SeriesDetailPage'),
  'SeriesDetailPage',
);
const TopicBankPage = lazyNamed(
  () => import('./pages/public/TopicBankPage'),
  'TopicBankPage',
);
const ResourceLibraryPage = lazyNamed(
  () => import('./pages/public/ResourceLibraryPage'),
  'ResourceLibraryPage',
);
const CommunityImpactPage = lazyNamed(
  () => import('./pages/public/CommunityImpactPage'),
  'CommunityImpactPage',
);
const MyEngagementPage = lazyNamed(
  () => import('./pages/me/MyEngagementPage'),
  'MyEngagementPage',
);
const AdminSeriesPage = lazyNamed(
  () => import('./pages/admin/AdminSeriesPage'),
  'AdminSeriesPage',
);
const AdminTopicBankPage = lazyNamed(
  () => import('./pages/admin/AdminTopicBankPage'),
  'AdminTopicBankPage',
);
const AdminAnalyticsPage = lazyNamed(
  () => import('./pages/admin/AdminAnalyticsPage'),
  'AdminAnalyticsPage',
);
const AdminChatopsPage = lazyNamed(
  () => import('./pages/admin/AdminChatopsPage'),
  'AdminChatopsPage',
);
const UnsubscribePage = lazyNamed(
  () => import('./pages/public/UnsubscribePage'),
  'UnsubscribePage',
);
const RsvpReconfirmPage = lazyNamed(
  () => import('./pages/public/RsvpReconfirmPage'),
  'RsvpReconfirmPage',
);
const PrivacyPolicyPage = lazyNamed(
  () => import('./pages/public/PrivacyPolicyPage'),
  'PrivacyPolicyPage',
);
const TermsOfServicePage = lazyNamed(
  () => import('./pages/public/TermsOfServicePage'),
  'TermsOfServicePage',
);
const LoginPage = lazyNamed(() => import('./pages/auth/LoginPage'), 'LoginPage');
const RegisterPage = lazyNamed(() => import('./pages/auth/RegisterPage'), 'RegisterPage');
const VerifyEmailPage = lazyNamed(
  () => import('./pages/auth/VerifyEmailPage'),
  'VerifyEmailPage',
);
const ForgotPasswordPage = lazyNamed(
  () => import('./pages/auth/ForgotPasswordPage'),
  'ForgotPasswordPage',
);
const ResetPasswordPage = lazyNamed(
  () => import('./pages/auth/ResetPasswordPage'),
  'ResetPasswordPage',
);
const AccountSuspendedPage = lazyNamed(
  () => import('./pages/auth/AccountSuspendedPage'),
  'AccountSuspendedPage',
);
const AccountPage = lazyNamed(() => import('./pages/me/AccountPage'), 'AccountPage');
const ApplyToSpeakPage = lazyNamed(
  () => import('./pages/me/ApplyToSpeakPage'),
  'ApplyToSpeakPage',
);
const EmailChangeConfirmPage = lazyNamed(
  () => import('./pages/me/EmailChangeConfirmPage'),
  'EmailChangeConfirmPage',
);
const EmailOwnershipConfirmPage = lazyNamed(
  () => import('./pages/me/EmailOwnershipConfirmPage'),
  'EmailOwnershipConfirmPage',
);
const MySubmissionDetailPage = lazyNamed(
  () => import('./pages/me/MySubmissionDetailPage'),
  'MySubmissionDetailPage',
);
const MySpeakerFeedbackDigestPrintPage = lazyNamed(
  () => import('./pages/me/MySpeakerFeedbackDigestPrintPage'),
  'MySpeakerFeedbackDigestPrintPage',
);
const MyStaffEventsPage = lazyNamed(
  () => import('./pages/me/MyStaffEventsPage'),
  'MyStaffEventsPage',
);
const MyCertificatePage = lazyNamed(
  () => import('./pages/me/MyCertificatePage'),
  'MyCertificatePage',
);
const CertificateVerifyPage = lazyNamed(
  () => import('./pages/public/CertificateVerifyPage'),
  'CertificateVerifyPage',
);
const NotificationsPage = lazyNamed(
  () => import('./pages/me/NotificationsPage'),
  'NotificationsPage',
);
const AdminEventsPage = lazyNamed(
  () => import('./pages/admin/AdminEventsPage'),
  'AdminEventsPage',
);
const AdminEventFormPage = lazyNamed(
  () => import('./pages/admin/AdminEventFormPage'),
  'AdminEventFormPage',
);
const MyEventsPage = lazy(() =>
  import('./pages/me/MyEventsPage').then((module) => ({ default: module.MyEventsPage })),
);
const EventParticipationView = lazy(() =>
  import('./components/me/EventParticipationView').then((module) => ({
    default: module.EventParticipationView,
  })),
);
const LegacyParticipationsRedirect = lazy(() =>
  import('./pages/me/LegacyMyRoutes').then((module) => ({
    default: module.LegacyParticipationsRedirect,
  })),
);
const LegacyTicketRedirect = lazy(() =>
  import('./pages/me/LegacyMyRoutes').then((module) => ({
    default: module.LegacyTicketRedirect,
  })),
);
const AdminEventDetailPage = lazyNamed(
  () => import('./pages/admin/AdminEventDetailPage'),
  'AdminEventDetailPage',
);
const AdminPrepTemplatesPage = lazyNamed(
  () => import('./pages/admin/AdminPrepTemplatesPage'),
  'AdminPrepTemplatesPage',
);
const AdminCheckInPage = lazyNamed(
  () => import('./pages/admin/AdminCheckInPage'),
  'AdminCheckInPage',
);
const AdminLuckyDrawPresentPage = lazyNamed(
  () => import('./pages/admin/AdminLuckyDrawPresentPage'),
  'AdminLuckyDrawPresentPage',
);
const AdminEventPollPresenterPage = lazyNamed(
  () => import('./pages/admin/AdminEventPollPresenterPage'),
  'AdminEventPollPresenterPage',
);
const AdminRegistrationDetailPage = lazyNamed(
  () => import('./pages/admin/AdminRegistrationDetailPage'),
  'AdminRegistrationDetailPage',
);
const AdminRegistrationsQueuePage = lazyNamed(
  () => import('./pages/admin/AdminRegistrationsQueuePage'),
  'AdminRegistrationsQueuePage',
);
const AdminReviewQueuePage = lazyNamed(
  () => import('./pages/admin/AdminReviewQueuePage'),
  'AdminReviewQueuePage',
);
const AdminSubmissionDetailPage = lazyNamed(
  () => import('./pages/admin/AdminSubmissionDetailPage'),
  'AdminSubmissionDetailPage',
);
const AdminUserDetailPage = lazyNamed(
  () => import('./pages/admin/AdminUserDetailPage'),
  'AdminUserDetailPage',
);
const AdminUsersPage = lazyNamed(
  () => import('./pages/admin/AdminUsersPage'),
  'AdminUsersPage',
);
const AdminSponsorsPage = lazyNamed(
  () => import('./pages/admin/AdminSponsorsPage'),
  'AdminSponsorsPage',
);
const AdminResourcesPage = lazyNamed(
  () => import('./pages/admin/AdminResourcesPage'),
  'AdminResourcesPage',
);
const AdminCheckInKioskPage = lazyNamed(
  () => import('./pages/admin/AdminCheckInKioskPage'),
  'AdminCheckInKioskPage',
);
const AdminNotificationsPage = lazyNamed(
  () => import('./pages/admin/AdminNotificationsPage'),
  'AdminNotificationsPage',
);
const AdminSettingsPage = lazyNamed(
  () => import('./pages/admin/AdminSettingsPage'),
  'AdminSettingsPage',
);
const AdminParticipationTrackingPage = lazy(() =>
  import('./pages/admin/AdminParticipationTrackingPage').then((module) => ({
    default: module.AdminParticipationTrackingPage,
  })),
);
const AdminHealthPage = lazyNamed(
  () => import('./pages/admin/AdminHealthPage'),
  'AdminHealthPage',
);
const AdminAuditLogsPage = lazyNamed(
  () => import('./pages/admin/AdminAuditLogsPage'),
  'AdminAuditLogsPage',
);
const NotFoundPage = lazyNamed(() => import('./pages/NotFoundPage'), 'NotFoundPage');

function RouteFallback() {
  return (
    <div className="route-loading-fallback" role="status" aria-live="polite">
      <span className="route-loading-indicator" aria-hidden="true" />
      <span>Loading page…</span>
    </div>
  );
}

function ClearChunkReloadOnMount({ pathname }: { pathname: string }) {
  useEffect(() => {
    clearChunkReloadMarker(pathname);
  }, [pathname]);
  return null;
}

function AccountRoute() {
  const { pathname, search, hash } = useLocation();
  const target = resolveAccountLocation(pathname, search, hash);
  if (target.pathname !== pathname || target.search !== search || target.hash !== hash) {
    return <Navigate replace to={target} />;
  }
  return <RequireAuth><AccountPage /></RequireAuth>;
}

function RouteGroup() {
  const location = useLocation();

  return (
    <RouteErrorBoundary resetKey={location.key}>
      <Suspense fallback={<RouteFallback />}>
        <ClearChunkReloadOnMount pathname={location.pathname} />
        <Outlet />
      </Suspense>
    </RouteErrorBoundary>
  );
}

const pageRoutes: RouteObject[] = [
  {
    element: <RouteGroup />,
    children: [
      { path: '/', element: <HomePage /> },
      { path: '/events', element: <EventsDiscoveryPage /> },
      { path: '/events/:eventId', element: <EventDetailPage /> },
      { path: '/series', element: <SeriesDirectoryPage /> },
      { path: '/series/:seriesId', element: <SeriesDetailPage /> },
      { path: '/topic-bank', element: <TopicBankPage /> },
      { path: '/topic-bank/:topicId', element: <TopicBankPage /> },
      { path: '/resources', element: <ResourceLibraryPage /> },
      { path: '/members/:memberId', element: <MemberProfilePage /> },
      { path: '/impact', element: <CommunityImpactPage /> },
      { path: '/speakers/:speakerId', element: <SpeakerPortfolioPage /> },
      { path: '/certificates/:certificateCode', element: <CertificateVerifyPage /> },
      { path: '/unsubscribe', element: <UnsubscribePage /> },
      { path: '/rsvp/reconfirm', element: <RsvpReconfirmPage /> },
      { path: '/privacy', element: <PrivacyPolicyPage /> },
      { path: '/privacy-policy', element: <Navigate replace to="/privacy" /> },
      { path: '/terms', element: <TermsOfServicePage /> },
      { path: '/terms-of-service', element: <Navigate replace to="/terms" /> },

      { path: '/login', element: <GuestOnly><LoginPage /></GuestOnly> },
      { path: '/register', element: <GuestOnly><RegisterPage /></GuestOnly> },
      { path: '/verify-email', element: <VerifyEmailPage /> },
      { path: '/forgot-password', element: <ForgotPasswordPage /> },
      { path: '/reset-password', element: <ResetPasswordPage /> },
      { path: '/account-suspended', element: <AccountSuspendedPage /> },

      { path: '/me', element: <RequireAuth><MyEventsPage /></RequireAuth> },
      { path: '/me/engagement', element: <RequireAuth><MyEngagementPage /></RequireAuth> },
      { path: ACCOUNT_PATHS.profile, element: <AccountRoute /> },
      { path: ACCOUNT_PATHS.notifications, element: <AccountRoute /> },
      { path: ACCOUNT_PATHS.security, element: <AccountRoute /> },
      { path: '/me/email-ownership', element: <RequireAuth><EmailOwnershipConfirmPage /></RequireAuth> },
      { path: '/me/email-change', element: <RequireAuth><EmailChangeConfirmPage /></RequireAuth> },
      { path: LEGACY_ACCOUNT_PATH, element: <AccountRoute /> },
      { path: '/events/:eventId/apply', element: <RequireAuth><ApplyToSpeakPage /></RequireAuth> },
      { path: '/events/:eventId/directory', element: <RequireAuth><EventDirectoryPage /></RequireAuth> },
      { path: '/me/events/:eventId', element: <RequireAuth><EventParticipationView /></RequireAuth> },
      { path: '/me/participations', element: <RequireAuth><LegacyParticipationsRedirect /></RequireAuth> },
      { path: '/me/registrations', element: <RequireAuth><LegacyParticipationsRedirect /></RequireAuth> },
      { path: '/me/participations/:participationId/ticket', element: <RequireAuth><LegacyTicketRedirect /></RequireAuth> },
      { path: '/me/participations/:participationId/certificate', element: <RequireAuth><MyCertificatePage /></RequireAuth> },
      { path: '/me/submissions/:submissionId', element: <RequireAuth><MySubmissionDetailPage /></RequireAuth> },
      { path: '/me/speaker-submissions/:submissionId/feedback-digest/print', element: <RequireAuth><MySpeakerFeedbackDigestPrintPage /></RequireAuth> },
      { path: '/me/staff-events', element: <RequireAuth><MyStaffEventsPage /></RequireAuth> },
      { path: '/me/notifications', element: <RequireAuth><NotificationsPage /></RequireAuth> },

      { path: '/admin/check-in', element: <RequireEventStaffOrAdmin><AdminCheckInPage /></RequireEventStaffOrAdmin> },
      { path: '/admin/check-in/kiosk', element: <RequireEventStaffOrAdmin><AdminCheckInKioskPage /></RequireEventStaffOrAdmin> },
      { path: '/admin/events', element: <RequireAdmin><AdminEventsPage /></RequireAdmin> },
      { path: '/admin/series', element: <RequireAdmin><AdminSeriesPage /></RequireAdmin> },
      { path: '/admin/topic-bank', element: <RequireAdmin><AdminTopicBankPage /></RequireAdmin> },
      { path: '/admin/analytics', element: <RequireAdmin><AdminAnalyticsPage /></RequireAdmin> },
      { path: '/admin/events/new', element: <RequireAdmin><AdminEventFormPage mode="create" /></RequireAdmin> },
      { path: '/admin/events/prep-templates', element: <RequireAdmin><AdminPrepTemplatesPage /></RequireAdmin> },
      { path: '/admin/events/:eventId', element: <RequireAdmin><AdminEventDetailPage /></RequireAdmin> },
      {
        path: '/admin/events/:eventId/lucky-draw/present',
        element: (
          <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}>
            <AdminLuckyDrawPresentPage />
          </RequireEventStaffOrAdmin>
        ),
      },
      {
        path: '/admin/events/:eventId/live-polls/present',
        element: (
          <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}>
            <AdminEventPollPresenterPage />
          </RequireEventStaffOrAdmin>
        ),
      },
      { path: '/admin/events/:eventId/edit', element: <RequireAdmin><AdminEventFormPage mode="edit" /></RequireAdmin> },
      { path: '/admin/registrations', element: <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}><AdminRegistrationsQueuePage /></RequireEventStaffOrAdmin> },
      { path: '/admin/participation-tracking', element: <RequireAdmin><AdminParticipationTrackingPage /></RequireAdmin> },
      { path: '/admin/registrations/:registrationId', element: <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}><AdminRegistrationDetailPage /></RequireEventStaffOrAdmin> },
      { path: '/admin/review', element: <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}><AdminReviewQueuePage /></RequireEventStaffOrAdmin> },
      { path: '/admin/submissions/:submissionId', element: <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}><AdminSubmissionDetailPage /></RequireEventStaffOrAdmin> },
      { path: '/admin/users', element: <RequireAdmin><AdminUsersPage /></RequireAdmin> },
      { path: '/admin/sponsors', element: <RequireAdmin><AdminSponsorsPage /></RequireAdmin> },
      {
        path: '/admin/resources',
        element: (
          <RequireEventStaffOrAdmin allowedRoles={['co_organizer']}>
            <AdminResourcesPage />
          </RequireEventStaffOrAdmin>
        ),
      },
      { path: '/admin/users/:userId', element: <RequireAdmin><AdminUserDetailPage /></RequireAdmin> },
      { path: '/admin/notifications', element: <RequireAdmin><AdminNotificationsPage /></RequireAdmin> },
      { path: '/admin/chatops', element: <RequireAdmin><AdminChatopsPage /></RequireAdmin> },
      { path: '/admin/settings', element: <RequireAdmin><AdminSettingsPage /></RequireAdmin> },
      { path: '/admin/health', element: <RequireAdmin><AdminHealthPage /></RequireAdmin> },
      { path: '/admin/audit-logs', element: <RequireAdmin><AdminAuditLogsPage /></RequireAdmin> },

      { path: '*', element: <NotFoundPage /> },
    ],
  },
];

function AppDataRoot() {
  return (
    <TooltipProvider>
      <AuthProvider>
        <NavigationScroll>
          <AppShell>
            <Outlet />
          </AppShell>
        </NavigationScroll>
        <Toaster position="bottom-right" />
      </AuthProvider>
    </TooltipProvider>
  );
}

export const appRoutes: RouteObject[] = [
  {
    element: <AppDataRoot />,
    children: pageRoutes,
  },
];

export function AppRoutes() {
  const routes = useRoutes(pageRoutes);
  return <AppShell>{routes}</AppShell>;
}

export default function App() {
  return (
    <TooltipProvider>
      <AuthProvider>
        <AppRoutes />
        <Toaster position="bottom-right" />
      </AuthProvider>
    </TooltipProvider>
  );
}
