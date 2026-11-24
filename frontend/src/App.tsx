import { lazy, Suspense, useEffect } from 'react';
import { Navigate, Outlet, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { AppShell } from './components/layout/AppShell';
import { GuestOnly, RequireAdmin, RequireAuth } from './components/layout/Guards';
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
const SpeakerPortfolioPage = lazyNamed(
  () => import('./pages/public/SpeakerPortfolioPage'),
  'SpeakerPortfolioPage',
);
const UnsubscribePage = lazyNamed(
  () => import('./pages/public/UnsubscribePage'),
  'UnsubscribePage',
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
const AdminCheckInPage = lazyNamed(
  () => import('./pages/admin/AdminCheckInPage'),
  'AdminCheckInPage',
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

/** The applicant profile now lives in the account settings page; keep the old URL working. */
function ProfileRedirect() {
  const { search } = useLocation();
  return <Navigate replace to={{ pathname: '/settings/notifications', search, hash: '#profile-details' }} />;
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

export function AppRoutes() {
  return (
    <AppShell>
      <Routes>
        <Route element={<RouteGroup />}>
          <Route path="/" element={<HomePage />} />
          <Route path="/events" element={<EventsDiscoveryPage />} />
          <Route path="/events/:eventId" element={<EventDetailPage />} />
          <Route path="/speakers/:speakerId" element={<SpeakerPortfolioPage />} />
          <Route path="/unsubscribe" element={<UnsubscribePage />} />
        </Route>

        <Route element={<RouteGroup />}>
          <Route
            path="/login"
            element={
              <GuestOnly>
                <LoginPage />
              </GuestOnly>
            }
          />
          <Route
            path="/register"
            element={
              <GuestOnly>
                <RegisterPage />
              </GuestOnly>
            }
          />
          <Route path="/verify-email" element={<VerifyEmailPage />} />
          <Route path="/forgot-password" element={<ForgotPasswordPage />} />
          <Route path="/reset-password" element={<ResetPasswordPage />} />
          <Route path="/account-suspended" element={<AccountSuspendedPage />} />
        </Route>

        <Route element={<RouteGroup />}>
          <Route
            path="/me"
            element={
              <RequireAuth>
                <MyEventsPage />
              </RequireAuth>
            }
          />
          <Route
            path="/me/profile"
            element={<ProfileRedirect />}
          />
          <Route
            path="/me/email-ownership"
            element={
              <RequireAuth>
                <EmailOwnershipConfirmPage />
              </RequireAuth>
            }
          />
          <Route
            path="/me/email-change"
            element={
              <RequireAuth>
                <EmailChangeConfirmPage />
              </RequireAuth>
            }
          />
          <Route
            path="/settings/notifications"
            element={
              <RequireAuth>
                <AccountPage />
              </RequireAuth>
            }
          />
          <Route
            path="/events/:eventId/apply"
            element={
              <RequireAuth>
                <ApplyToSpeakPage />
              </RequireAuth>
            }
          />
          <Route
            path="/me/events/:eventId"
            element={
              <RequireAuth>
                <EventParticipationView />
              </RequireAuth>
            }
          />
          <Route
            path="/me/participations"
            element={
              <RequireAuth>
                <LegacyParticipationsRedirect />
              </RequireAuth>
            }
          />
          <Route
            path="/me/registrations"
            element={
              <RequireAuth>
                <LegacyParticipationsRedirect />
              </RequireAuth>
            }
          />
          <Route
            path="/me/participations/:participationId/ticket"
            element={
              <RequireAuth>
                <LegacyTicketRedirect />
              </RequireAuth>
            }
          />
          <Route
            path="/me/submissions/:submissionId"
            element={
              <RequireAuth>
                <MySubmissionDetailPage />
              </RequireAuth>
            }
          />
        </Route>

        <Route element={<RouteGroup />}>
          <Route
            path="/admin/check-in"
            element={
              <RequireAdmin>
                <AdminCheckInPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/events"
            element={
              <RequireAdmin>
                <AdminEventsPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/events/new"
            element={
              <RequireAdmin>
                <AdminEventFormPage mode="create" />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/events/:eventId"
            element={
              <RequireAdmin>
                <AdminEventDetailPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/events/:eventId/edit"
            element={
              <RequireAdmin>
                <AdminEventFormPage mode="edit" />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/registrations"
            element={
              <RequireAdmin>
                <AdminRegistrationsQueuePage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/participation-tracking"
            element={
              <RequireAdmin>
                <AdminParticipationTrackingPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/registrations/:registrationId"
            element={
              <RequireAdmin>
                <AdminRegistrationDetailPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/review"
            element={
              <RequireAdmin>
                <AdminReviewQueuePage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/submissions/:submissionId"
            element={
              <RequireAdmin>
                <AdminSubmissionDetailPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/users"
            element={
              <RequireAdmin>
                <AdminUsersPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/users/:userId"
            element={
              <RequireAdmin>
                <AdminUserDetailPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/notifications"
            element={
              <RequireAdmin>
                <AdminNotificationsPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/settings"
            element={
              <RequireAdmin>
                <AdminSettingsPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/health"
            element={
              <RequireAdmin>
                <AdminHealthPage />
              </RequireAdmin>
            }
          />
          <Route
            path="/admin/audit-logs"
            element={
              <RequireAdmin>
                <AdminAuditLogsPage />
              </RequireAdmin>
            }
          />
        </Route>

        <Route element={<RouteGroup />}>
          <Route path="*" element={<NotFoundPage />} />
        </Route>
      </Routes>
    </AppShell>
  );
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
