import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P3-F03 Organizer ChatOps Webhooks E2E', () => {
  test('enforces admin-only RBAC and SSRF validation on backend API, surfaces health/settings links, and passes responsive WCAG/CSP checks', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    // 1. Non-admin members receive 403 on backend ChatOps APIs and cannot access /admin/chatops.
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('chatops-e2e-member'),
      name: 'ChatOps Non-Admin Member',
      subscribe: false,
    });
    const memberAuth = await apiLogin(request, member.email, member.password);

    const memberEndpointsRes = await request.get('/api/v1/admin/chatops/endpoints', {
      headers: memberAuth.headers,
    });
    expect(memberEndpointsRes.status()).toBe(403);

    const memberDeliveriesRes = await request.get('/api/v1/admin/chatops/deliveries', {
      headers: memberAuth.headers,
    });
    expect(memberDeliveriesRes.status()).toBe(403);

    // 2. Backend SSRF egress guard blocks HTTP, localhost, IMDS, and arbitrary domains before outbound connect.
    const blockedUrls = [
      'http://discord.com/api/webhooks/123456/abcdef',
      'https://169.254.169.254/latest/meta-data',
      'https://127.0.0.1/api/webhooks/123456/abcdef',
      'https://evil.example/api/webhooks/123456/abcdef',
    ];
    for (const blockedUrl of blockedUrls) {
      const ssrfRes = await request.post('/api/v1/admin/chatops/endpoints', {
        headers: adminAuth.headers,
        data: {
          name: 'Blocked SSRF Probe',
          provider: 'discord',
          webhook_url: blockedUrl,
          enabled_triggers: ['speaker_submission_received'],
        },
      });
      expect(ssrfRes.status()).toBe(400);
    }

    // 3. Admin navigates Settings, Health, and /admin/chatops with deterministic UI CRUD flow & responsive viewports.
    const adminContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const adminPage = await adminContext.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    await adminPage.goto('/admin/settings');
    await expect(adminPage.getByRole('link', { name: /Manage ChatOps webhooks/i })).toHaveAttribute(
      'href',
      '/admin/chatops',
    );
    await assertCleanPage(adminPage, '/admin/settings');

    await adminPage.goto('/admin/health');
    await expect(adminPage.getByRole('heading', { name: 'ChatOps webhooks' })).toBeVisible();
    await assertCleanPage(adminPage, '/admin/health');

    // Intercept ChatOps JSON endpoints inside the browser test so Discord/Slack/Telegram CRUD UI stays deterministic even in offline CI containers.
    const storedEndpoints: Array<Record<string, unknown>> = [];
    const storedDeliveries: Array<Record<string, unknown>> = [];

    await adminPage.route('**/api/v1/admin/chatops/endpoints**', async (route) => {
      const req = route.request();
      const url = new URL(req.url());
      if (req.method() === 'GET') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            endpoints: storedEndpoints,
            max_endpoints: 20,
            chatops_enabled: true,
          }),
        });
        return;
      }
      if (req.method() === 'POST' && url.pathname.endsWith('/test')) {
        const epId = url.pathname.split('/').slice(-2)[0];
        const ep = storedEndpoints.find((item) => item.id === epId) ?? storedEndpoints[0];
        const delivery = {
          id: `del-e2e-${storedDeliveries.length + 1}`,
          endpoint_id: ep.id,
          endpoint_name: ep.name,
          provider: ep.provider,
          event_id: ep.event_id ?? null,
          event_title: null,
          trigger_type: 'chatops_test',
          status: 'sent',
          attempt_count: 1,
          max_attempts: 5,
          http_status: 204,
          error_code: null,
          error_summary: null,
          next_attempt_at: new Date().toISOString(),
          sent_at: new Date().toISOString(),
          created_at: new Date().toISOString(),
        };
        storedDeliveries.unshift(delivery);
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({ delivery }),
        });
        return;
      }
      if (req.method() === 'POST') {
        const payload = req.postDataJSON() as Record<string, unknown>;
        const created = {
          id: `ep-e2e-${storedEndpoints.length + 1}`,
          name: payload.name,
          provider: payload.provider,
          event_id: payload.event_id ?? null,
          event_title: null,
          secret_hint: '****e2e1',
          telegram_chat_id: payload.telegram_chat_id ?? null,
          telegram_thread_id: payload.telegram_thread_id ?? null,
          enabled_triggers: payload.enabled_triggers ?? [],
          threshold_config: payload.threshold_config ?? {},
          is_enabled: payload.is_enabled ?? true,
          consecutive_failures: 0,
          auto_disabled_reason: null,
          last_delivery_at: null,
          created_at: new Date().toISOString(),
          updated_at: new Date().toISOString(),
        };
        storedEndpoints.push(created);
        await route.fulfill({
          status: 201,
          contentType: 'application/json',
          body: JSON.stringify(created),
        });
        return;
      }
      if (req.method() === 'PATCH') {
        const epId = url.pathname.split('/').pop()!;
        const payload = req.postDataJSON() as Record<string, unknown>;
        const idx = storedEndpoints.findIndex((item) => item.id === epId);
        if (idx >= 0) {
          storedEndpoints[idx] = {
            ...storedEndpoints[idx],
            ...payload,
            auto_disabled_reason: null,
            updated_at: new Date().toISOString(),
          };
          await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify(storedEndpoints[idx]),
          });
          return;
        }
      }
      if (req.method() === 'DELETE') {
        const epId = url.pathname.split('/').pop()!;
        const idx = storedEndpoints.findIndex((item) => item.id === epId);
        if (idx >= 0) storedEndpoints.splice(idx, 1);
        await route.fulfill({ status: 204 });
        return;
      }
      await route.continue();
    });

    await adminPage.route('**/api/v1/admin/chatops/deliveries**', async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          data: storedDeliveries,
          meta: {
            page: 1,
            page_size: 20,
            total_pages: storedDeliveries.length > 0 ? 1 : 0,
            total_items: storedDeliveries.length,
          },
        }),
      });
    });

    await adminPage.goto('/admin/chatops');
    await expect(adminPage.getByRole('heading', { name: 'ChatOps webhooks' })).toBeVisible();

    // Create Discord endpoint, test ping, view delivery log, then remove.
    await adminPage.getByRole('button', { name: /Add webhook endpoint/i }).first().click();
    const modal = adminPage.getByRole('dialog');
    await expect(modal).toBeVisible();
    await modal.getByLabel(/Endpoint name/i).fill('E2E Discord Organizers');
    await modal.locator('#chatops-webhook-url').fill('https://discord.com/api/webhooks/111222/secret-e2e-token');
    await modal.getByRole('button', { name: /Create endpoint/i }).click();

    await expect(adminPage.getByRole('heading', { name: 'E2E Discord Organizers' })).toBeVisible();
    await adminPage.getByRole('button', { name: 'Send test ping to E2E Discord Organizers' }).click();
    await expect(adminPage.getByText(/Test ping delivered/i)).toBeVisible();

    await adminPage.getByRole('tab', { name: 'Delivery history' }).click();
    await expect(adminPage.getByText('HTTP 204').first()).toBeVisible();

    for (const width of [375, 768, 1440]) {
      await adminPage.setViewportSize({ width, height: 900 });
      await assertNoHorizontalOverflow(adminPage, `/admin/chatops@${width}`);
    }

    await adminPage.getByRole('tab', { name: /Endpoints/i }).click();
    await adminPage.getByRole('button', { name: 'Delete E2E Discord Organizers' }).click();
    await adminPage.getByRole('dialog').getByRole('button', { name: /Delete endpoint/i }).click();
    await expect(adminPage.getByText(/No ChatOps webhook endpoints configured/i)).toBeVisible();

    await assertCleanPage(adminPage, '/admin/chatops');
    await adminContext.close();
  });
});
