import { Suspense, useEffect, type ReactNode } from 'react';
import { Navigate, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from './context/AuthContext';
import { ThemeProvider } from './context/ThemeContext';
import { I18nProvider, useI18n } from './i18n/I18nContext';
import { AppShell } from './components/layout/AppShell';
import { ChunkErrorBoundary } from './components/layout/ChunkErrorBoundary';
import { GuestOnly, RequireAdmin, RequireAuth } from './components/layout/Guards';
import { LoadingState } from './components/ui/Feedback';
import { clearChunkReloadMarker, lazyNamed } from './lib/lazyRoute';

// Eager public discovery & core auth routes (instant first paint)
import { EventsDiscoveryPage } from './pages/public/EventsDiscoveryPage';
import { EventDetailPage } from './pages/public/EventDetailPage';
import { LoginPage } from './pages/auth/LoginPage';
import { RegisterPage } from './pages/auth/RegisterPage';
import { NotFoundPage } from './pages/NotFoundPage';

// Lazy-loaded secondary public, auth-token, participant, and all admin routes
const SpeakerPortfolioPage = lazyNamed(
  () => import('./pages/public/SpeakerPortfolioPage'),
  'SpeakerPortfolioPage',
);
const UnsubscribePage = lazyNamed(
  () => import('./pages/public/UnsubscribePage'),
  'UnsubscribePage',
);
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
const MyParticipationsPage = lazyNamed(
  () => import('./pages/me/MyParticipationsPage'),
  'MyParticipationsPage',
);
const MySubmissionDetailPage = lazyNamed(
  () => import('./pages/me/MySubmissionDetailPage'),
  'MySubmissionDetailPage',
);
const MyTicketPage = lazyNamed(() => import('./pages/me/MyTicketPage'), 'MyTicketPage');

const AdminEventsPage = lazyNamed(
  () => import('./pages/admin/AdminEventsPage'),
  'AdminEventsPage',
);
const AdminEventFormPage = lazyNamed(
  () => import('./pages/admin/AdminEventFormPage'),
  'AdminEventFormPage',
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
const AdminWaitlistPage = lazyNamed(
  () => import('./pages/admin/AdminWaitlistPage'),
  'AdminWaitlistPage',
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
const AdminHealthPage = lazyNamed(
  () => import('./pages/admin/AdminHealthPage'),
  'AdminHealthPage',
);
const AdminAuditLogsPage = lazyNamed(
  () => import('./pages/admin/AdminAuditLogsPage'),
  'AdminAuditLogsPage',
);

function ClearChunkReloadOnMount({ pathname }: { pathname: string }) {
  useEffect(() => {
    clearChunkReloadMarker(pathname);
  }, [pathname]);
  return null;
}

function RouteSuspense({ children }: { children: ReactNode }) {
  const location = useLocation();
  const { t } = useI18n();
  return (
    <ChunkErrorBoundary resetKey={location.pathname}>
      <Suspense fallback={<LoadingState label={t('meta.routeSuspenseLoading')} />}>
        <ClearChunkReloadOnMount pathname={location.pathname} />
        {children}
      </Suspense>
    </ChunkErrorBoundary>
  );
}

export function AppRoutes() {
  return (
    <AppShell>
      <Routes>
        <Route path="/" element={<Navigate to="/events" replace />} />
        <Route path="/events" element={<EventsDiscoveryPage />} />
        <Route path="/events/:eventId" element={<EventDetailPage />} />
        <Route
          path="/speakers/:speakerId"
          element={
            <RouteSuspense>
              <SpeakerPortfolioPage />
            </RouteSuspense>
          }
        />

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
        <Route
          path="/verify-email"
          element={
            <RouteSuspense>
              <VerifyEmailPage />
            </RouteSuspense>
          }
        />
        <Route
          path="/forgot-password"
          element={
            <RouteSuspense>
              <ForgotPasswordPage />
            </RouteSuspense>
          }
        />
        <Route
          path="/reset-password"
          element={
            <RouteSuspense>
              <ResetPasswordPage />
            </RouteSuspense>
          }
        />
        <Route
          path="/unsubscribe"
          element={
            <RouteSuspense>
              <UnsubscribePage />
            </RouteSuspense>
          }
        />
        <Route
          path="/account-suspended"
          element={
            <RouteSuspense>
              <AccountSuspendedPage />
            </RouteSuspense>
          }
        />

        <Route
          path="/me"
          element={
            <RequireAuth>
              <RouteSuspense>
                <AccountPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/email-ownership"
          element={
            <RequireAuth>
              <RouteSuspense>
                <EmailOwnershipConfirmPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/email-change"
          element={
            <RequireAuth>
              <RouteSuspense>
                <EmailChangeConfirmPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/settings/notifications"
          element={
            <RequireAuth>
              <RouteSuspense>
                <AccountPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/events/:eventId/apply"
          element={
            <RequireAuth>
              <RouteSuspense>
                <ApplyToSpeakPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/participations"
          element={
            <RequireAuth>
              <RouteSuspense>
                <MyParticipationsPage defaultTab="registrations" />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/registrations"
          element={
            <RequireAuth>
              <RouteSuspense>
                <MyParticipationsPage defaultTab="registrations" />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/participations/:participationId/ticket"
          element={
            <RequireAuth>
              <RouteSuspense>
                <MyTicketPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />
        <Route
          path="/me/submissions/:submissionId"
          element={
            <RequireAuth>
              <RouteSuspense>
                <MySubmissionDetailPage />
              </RouteSuspense>
            </RequireAuth>
          }
        />

        <Route
          path="/admin/check-in"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminCheckInPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/events"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminEventsPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/events/new"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminEventFormPage mode="create" />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/events/:eventId"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminEventDetailPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/events/:eventId/edit"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminEventFormPage mode="edit" />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/registrations"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminRegistrationsQueuePage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/waitlist"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminWaitlistPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/registrations/:registrationId"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminRegistrationDetailPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/review"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminReviewQueuePage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/submissions/:submissionId"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminSubmissionDetailPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/users"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminUsersPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/users/:userId"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminUserDetailPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/notifications"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminNotificationsPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/settings"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminSettingsPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/health"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminHealthPage />
              </RouteSuspense>
            </RequireAdmin>
          }
        />
        <Route
          path="/admin/audit-logs"
          element={
            <RequireAdmin>
              <RouteSuspense>
                <AdminAuditLogsPage />
              </RouteSuspense>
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
    <I18nProvider>
      <ThemeProvider>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </ThemeProvider>
    </I18nProvider>
  );
}
