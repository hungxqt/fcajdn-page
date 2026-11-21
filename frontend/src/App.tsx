import { Route, Routes } from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { AppShell } from './components/layout/AppShell';
import { GuestOnly, RequireAdmin, RequireAuth } from './components/layout/Guards';
import { HomePage } from './pages/public/HomePage';
import { EventsDiscoveryPage } from './pages/public/EventsDiscoveryPage';
import { EventDetailPage } from './pages/public/EventDetailPage';
import { UnsubscribePage } from './pages/public/UnsubscribePage';
import { LoginPage } from './pages/auth/LoginPage';
import { RegisterPage } from './pages/auth/RegisterPage';
import { VerifyEmailPage } from './pages/auth/VerifyEmailPage';
import { ForgotPasswordPage } from './pages/auth/ForgotPasswordPage';
import { ResetPasswordPage } from './pages/auth/ResetPasswordPage';
import { AccountSuspendedPage } from './pages/auth/AccountSuspendedPage';
import { AccountPage } from './pages/me/AccountPage';
import { ApplyToSpeakPage } from './pages/me/ApplyToSpeakPage';
import { EmailChangeConfirmPage } from './pages/me/EmailChangeConfirmPage';
import { EmailOwnershipConfirmPage } from './pages/me/EmailOwnershipConfirmPage';
import { MyParticipationsPage } from './pages/me/MyParticipationsPage';
import { MySubmissionDetailPage } from './pages/me/MySubmissionDetailPage';
import { MyTicketPage } from './pages/me/MyTicketPage';
import { AdminEventsPage } from './pages/admin/AdminEventsPage';
import { AdminEventFormPage } from './pages/admin/AdminEventFormPage';
import { AdminEventDetailPage } from './pages/admin/AdminEventDetailPage';
import { AdminCheckInPage } from './pages/admin/AdminCheckInPage';
import { AdminRegistrationDetailPage } from './pages/admin/AdminRegistrationDetailPage';
import { AdminRegistrationsQueuePage } from './pages/admin/AdminRegistrationsQueuePage';
import { AdminWaitlistPage } from './pages/admin/AdminWaitlistPage';
import { AdminReviewQueuePage } from './pages/admin/AdminReviewQueuePage';
import { AdminSubmissionDetailPage } from './pages/admin/AdminSubmissionDetailPage';
import { AdminUserDetailPage } from './pages/admin/AdminUserDetailPage';
import { AdminUsersPage } from './pages/admin/AdminUsersPage';
import { AdminNotificationsPage } from './pages/admin/AdminNotificationsPage';
import { AdminSettingsPage } from './pages/admin/AdminSettingsPage';
import { AdminHealthPage } from './pages/admin/AdminHealthPage';
import { AdminAuditLogsPage } from './pages/admin/AdminAuditLogsPage';
import { NotFoundPage } from './pages/NotFoundPage';
import { Toaster } from './components/ui/shadcn/sonner';
import { TooltipProvider } from './components/ui/shadcn/tooltip';

export function AppRoutes() {
  return (
    <AppShell>
      <Routes>
        <Route path="/" element={<HomePage />} />
        <Route path="/events" element={<EventsDiscoveryPage />} />
        <Route path="/events/:eventId" element={<EventDetailPage />} />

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
        <Route path="/unsubscribe" element={<UnsubscribePage />} />
        <Route path="/account-suspended" element={<AccountSuspendedPage />} />

        <Route
          path="/me"
          element={
            <RequireAuth>
              <AccountPage />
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

        <Route path="*" element={<NotFoundPage />} />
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
