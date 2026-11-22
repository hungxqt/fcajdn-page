import { lazy, Suspense } from 'react';
import { Outlet, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { AppShell } from './components/layout/AppShell';
import { GuestOnly, RequireAdmin, RequireAuth } from './components/layout/Guards';
import { RouteErrorBoundary } from './components/layout/RouteErrorBoundary';
import { Toaster } from './components/ui/shadcn/sonner';
import { TooltipProvider } from './components/ui/shadcn/tooltip';

const HomePage = lazy(() =>
  import('./pages/public/HomePage').then((module) => ({ default: module.HomePage })),
);
const EventsDiscoveryPage = lazy(() =>
  import('./pages/public/EventsDiscoveryPage').then((module) => ({
    default: module.EventsDiscoveryPage,
  })),
);
const EventDetailPage = lazy(() =>
  import('./pages/public/EventDetailPage').then((module) => ({
    default: module.EventDetailPage,
  })),
);
const UnsubscribePage = lazy(() =>
  import('./pages/public/UnsubscribePage').then((module) => ({
    default: module.UnsubscribePage,
  })),
);
const LoginPage = lazy(() =>
  import('./pages/auth/LoginPage').then((module) => ({ default: module.LoginPage })),
);
const RegisterPage = lazy(() =>
  import('./pages/auth/RegisterPage').then((module) => ({ default: module.RegisterPage })),
);
const VerifyEmailPage = lazy(() =>
  import('./pages/auth/VerifyEmailPage').then((module) => ({
    default: module.VerifyEmailPage,
  })),
);
const ForgotPasswordPage = lazy(() =>
  import('./pages/auth/ForgotPasswordPage').then((module) => ({
    default: module.ForgotPasswordPage,
  })),
);
const ResetPasswordPage = lazy(() =>
  import('./pages/auth/ResetPasswordPage').then((module) => ({
    default: module.ResetPasswordPage,
  })),
);
const AccountSuspendedPage = lazy(() =>
  import('./pages/auth/AccountSuspendedPage').then((module) => ({
    default: module.AccountSuspendedPage,
  })),
);
const AccountPage = lazy(() =>
  import('./pages/me/AccountPage').then((module) => ({ default: module.AccountPage })),
);
const ProfilePage = lazy(() =>
  import('./pages/me/ProfilePage').then((module) => ({ default: module.ProfilePage })),
);
const ApplyToSpeakPage = lazy(() =>
  import('./pages/me/ApplyToSpeakPage').then((module) => ({
    default: module.ApplyToSpeakPage,
  })),
);
const EmailChangeConfirmPage = lazy(() =>
  import('./pages/me/EmailChangeConfirmPage').then((module) => ({
    default: module.EmailChangeConfirmPage,
  })),
);
const EmailOwnershipConfirmPage = lazy(() =>
  import('./pages/me/EmailOwnershipConfirmPage').then((module) => ({
    default: module.EmailOwnershipConfirmPage,
  })),
);
const MyParticipationsPage = lazy(() =>
  import('./pages/me/MyParticipationsPage').then((module) => ({
    default: module.MyParticipationsPage,
  })),
);
const MySubmissionDetailPage = lazy(() =>
  import('./pages/me/MySubmissionDetailPage').then((module) => ({
    default: module.MySubmissionDetailPage,
  })),
);
const MyTicketPage = lazy(() =>
  import('./pages/me/MyTicketPage').then((module) => ({ default: module.MyTicketPage })),
);
const AdminEventsPage = lazy(() =>
  import('./pages/admin/AdminEventsPage').then((module) => ({
    default: module.AdminEventsPage,
  })),
);
const AdminEventFormPage = lazy(() =>
  import('./pages/admin/AdminEventFormPage').then((module) => ({
    default: module.AdminEventFormPage,
  })),
);
const AdminEventDetailPage = lazy(() =>
  import('./pages/admin/AdminEventDetailPage').then((module) => ({
    default: module.AdminEventDetailPage,
  })),
);
const AdminCheckInPage = lazy(() =>
  import('./pages/admin/AdminCheckInPage').then((module) => ({
    default: module.AdminCheckInPage,
  })),
);
const AdminRegistrationDetailPage = lazy(() =>
  import('./pages/admin/AdminRegistrationDetailPage').then((module) => ({
    default: module.AdminRegistrationDetailPage,
  })),
);
const AdminRegistrationsQueuePage = lazy(() =>
  import('./pages/admin/AdminRegistrationsQueuePage').then((module) => ({
    default: module.AdminRegistrationsQueuePage,
  })),
);
const AdminWaitlistPage = lazy(() =>
  import('./pages/admin/AdminWaitlistPage').then((module) => ({
    default: module.AdminWaitlistPage,
  })),
);
const AdminReviewQueuePage = lazy(() =>
  import('./pages/admin/AdminReviewQueuePage').then((module) => ({
    default: module.AdminReviewQueuePage,
  })),
);
const AdminParticipationTrackingPage = lazy(() =>
  import('./pages/admin/AdminParticipationTrackingPage').then((module) => ({
    default: module.AdminParticipationTrackingPage,
  })),
);
const AdminSubmissionDetailPage = lazy(() =>
  import('./pages/admin/AdminSubmissionDetailPage').then((module) => ({
    default: module.AdminSubmissionDetailPage,
  })),
);
const AdminUserDetailPage = lazy(() =>
  import('./pages/admin/AdminUserDetailPage').then((module) => ({
    default: module.AdminUserDetailPage,
  })),
);
const AdminUsersPage = lazy(() =>
  import('./pages/admin/AdminUsersPage').then((module) => ({
    default: module.AdminUsersPage,
  })),
);
const AdminNotificationsPage = lazy(() =>
  import('./pages/admin/AdminNotificationsPage').then((module) => ({
    default: module.AdminNotificationsPage,
  })),
);
const AdminSettingsPage = lazy(() =>
  import('./pages/admin/AdminSettingsPage').then((module) => ({
    default: module.AdminSettingsPage,
  })),
);
const AdminHealthPage = lazy(() =>
  import('./pages/admin/AdminHealthPage').then((module) => ({
    default: module.AdminHealthPage,
  })),
);
const AdminAuditLogsPage = lazy(() =>
  import('./pages/admin/AdminAuditLogsPage').then((module) => ({
    default: module.AdminAuditLogsPage,
  })),
);
const NotFoundPage = lazy(() =>
  import('./pages/NotFoundPage').then((module) => ({ default: module.NotFoundPage })),
);

function RouteFallback() {
  return (
    <div className="route-loading-fallback" role="status" aria-live="polite">
      <span className="route-loading-indicator" aria-hidden="true" />
      <span>Loading page…</span>
    </div>
  );
}

function RouteGroup() {
  const location = useLocation();

  return (
    <RouteErrorBoundary resetKey={location.key}>
      <Suspense fallback={<RouteFallback />}>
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
                <AccountPage />
              </RequireAuth>
            }
          />
          <Route
            path="/me/profile"
            element={
              <RequireAuth>
                <ProfilePage />
              </RequireAuth>
            }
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
            path="/me/participations"
            element={
              <RequireAuth>
                <MyParticipationsPage defaultTab="registrations" />
              </RequireAuth>
            }
          />
          <Route
            path="/me/registrations"
            element={
              <RequireAuth>
                <MyParticipationsPage defaultTab="registrations" />
              </RequireAuth>
            }
          />
          <Route
            path="/me/participations/:participationId/ticket"
            element={
              <RequireAuth>
                <MyTicketPage />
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
            path="/admin/waitlist"
            element={
              <RequireAdmin>
                <AdminWaitlistPage />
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
