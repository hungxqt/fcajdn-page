import { expect, test } from '@playwright/test';
import {
  BASE_URL,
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

test.describe('Community Resource Library end-to-end flow', () => {
  test('admin curates a guide, visitor searches with Vietnamese folding, member reports broken link, admin resolves report', async ({
    browser,
    request,
  }) => {
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const guideTitle = `Hướng dẫn Bảo mật Serverless ${Date.now()}`;
    const guideUrl = 'https://docs.aws.amazon.com/lambda/latest/dg/welcome.html';
    const updatedUrl = 'https://docs.aws.amazon.com/lambda/latest/dg/security.html';

    // 1. Admin creates a featured curated resource via AdminResourcesPage UI
    const adminCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const adminPage = await adminCtx.newPage();
    await attachCspAndErrorGuards(adminPage);
    await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);

    await adminPage.goto('/admin/resources');
    await expect(adminPage.getByRole('heading', { name: 'Manage resources' })).toBeVisible();
    await assertNoHorizontalOverflow(adminPage, '/admin/resources (desktop)');
    await assertCleanPage(adminPage, '/admin/resources');

    await adminPage.getByRole('button', { name: 'Add resource' }).click();
    const editorDialog = adminPage.getByRole('dialog', { name: 'Add curated resource' });
    await editorDialog.getByLabel(/Title/i).fill(guideTitle);
    await editorDialog.getByLabel(/HTTPS URL/i).fill(guideUrl);
    await editorDialog.getByLabel(/Summary/i).fill('Practical security checklist for production Lambda workloads.');
    await editorDialog.getByRole('button', { name: 'Create resource' }).click();
    await expect(adminPage.getByRole('heading', { name: guideTitle })).toBeVisible();
    await assertCleanPage(adminPage, '/admin/resources after create');

    // 2. Guest visits /resources on desktop & mobile 375x812, searches with ASCII Vietnamese folding ("bao mat")
    const publicCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const publicPage = await publicCtx.newPage();
    await attachCspAndErrorGuards(publicPage);

    await publicPage.goto('/resources');
    await expect(publicPage.getByRole('heading', { name: 'Community Resource Library' })).toBeVisible();
    await expect(publicPage.getByText(guideTitle)).toBeVisible();
    await assertNoHorizontalOverflow(publicPage, '/resources (desktop)');
    await assertCleanPage(publicPage, '/resources (desktop)');

    // Keep the external tab offline while exercising the real guest open counter.
    await publicCtx.route(guideUrl, (route) => route.fulfill({ status: 204 }));
    const card = publicPage.locator('[data-slot="resource-card"]').filter({ hasText: guideTitle });
    const link = card.getByRole('link', { name: 'Open resource' });
    await expect(link).toHaveAttribute('href', guideUrl);
    await expect(card.getByText('0 views', { exact: true })).toBeVisible();
    const openResponse = publicPage.waitForResponse('**/api/v1/resources/community_resource/*/open');
    await link.click();
    const opened = await openResponse;
    expect(opened.request().method()).toBe('POST');
    expect(opened.status()).toBe(200);
    expect(await opened.json()).toMatchObject({ source_kind: 'community_resource', access_count: 1 });
    await expect(card.getByText('1 view', { exact: true })).toBeVisible();

    await publicPage.getByLabel('Search resources').fill('bao mat');
    await publicPage.getByRole('button', { name: 'Search' }).click();
    await expect(publicPage.getByText(guideTitle)).toBeVisible();

    await publicPage.setViewportSize({ width: 375, height: 812 });
    await assertNoHorizontalOverflow(publicPage, '/resources (375x812)');
    await assertCleanPage(publicPage, '/resources (375x812)');
    await publicCtx.close();

    // 3. Verified member logs in and submits a broken-link report via ReportResourceDialog
    const member = await apiRegisterAndVerify(request, {
      email: uniqueEmail('e2e-resource-reporter'),
      name: 'E2E Resource Reporter',
    });

    const memberCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const memberPage = await memberCtx.newPage();
    await attachCspAndErrorGuards(memberPage);
    await loginViaUi(memberPage, member.email, member.password);

    await memberPage.goto('/resources');
    await memberPage.getByRole('button', { name: `Report issue for ${guideTitle}` }).click();
    const reportDialog = memberPage.getByRole('dialog', { name: 'Report resource issue' });
    await expect(reportDialog).toBeVisible();
    await reportDialog.getByLabel(/Additional details/i).fill('Target page moved to security section.');
    await reportDialog.getByRole('button', { name: 'Submit report' }).click();
    await expect(memberPage.getByText(/Thanks for flagging/i)).toBeVisible();
    await assertCleanPage(memberPage, '/resources member report');
    await memberCtx.close();

    // 4. Admin opens Broken-link reports tab, resolves report with updated URL
    await adminPage.getByRole('tab', { name: /Broken-link reports/i }).click();
    await expect(adminPage.getByText(guideTitle, { exact: true })).toBeVisible();
    await adminPage.getByRole('button', { name: 'Resolve' }).first().click();

    const triageDialog = adminPage.getByRole('dialog', { name: 'Resolve resource report' });
    await expect(triageDialog).toBeVisible();
    await triageDialog.getByLabel(/Updated HTTPS URL/i).fill(updatedUrl);
    await triageDialog.getByLabel(/Update resource health/i).selectOption('healthy');
    await triageDialog.getByLabel(/Resolution note/i).fill('Updated link in E2E verification.');
    await triageDialog.getByRole('button', { name: 'Confirm resolved' }).click();
    await expect(adminPage.getByText(/Report resolved cleanly/i)).toBeVisible();
    await assertCleanPage(adminPage, '/admin/resources triage');
    await adminCtx.close();

    // Confirm updated URL is reflected via API read
    const resList = await request.get(`${BASE_URL}/api/v1/resources?q=bao%20mat`, {
      headers: adminAuth.headers,
    });
    expect(resList.ok()).toBeTruthy();
    const body = (await resList.json()) as { data: Array<{ title: string; url: string | null }> };
    const matched = body.data.find((item) => item.title === guideTitle);
    expect(matched?.url).toBe(updatedUrl);
  });
});
