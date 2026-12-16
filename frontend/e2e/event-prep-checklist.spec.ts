import { expect, test } from '@playwright/test';
import {
  E2E_ADMIN_EMAIL,
  E2E_ADMIN_PASSWORD,
  apiCreateAndPublishEvent,
  apiLogin,
  apiRegisterAndVerify,
  assertCleanPage,
  assertNoHorizontalOverflow,
  attachCspAndErrorGuards,
  fillDateTime,
  loginViaUi,
  uniqueEmail,
} from './helpers';

test.describe('P3-F04 Event Prep Checklist E2E', () => {
  test('enforces organizer-only authz, applies seeded template, tracks overdue/progress, clones shifted tasks, and manages templates', async ({
    browser,
    request,
  }) => {
    test.setTimeout(90_000);
    const adminAuth = await apiLogin(request, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
    const suffix = Date.now().toString(36);

    // Event starts in 10 days so seeded -21d and -14d prep tasks immediately show as overdue.
    const eventId = await apiCreateAndPublishEvent(request, adminAuth, {
      title: `AWS Meetup Prep ${suffix}`,
      capacity: 50,
      startsInMinutes: 10 * 24 * 60,
    });

    const coOrg = await apiRegisterAndVerify(request, {
      email: uniqueEmail('prep-coorg'),
      name: `Prep CoOrg ${suffix}`,
    });
    const gateStaff = await apiRegisterAndVerify(request, {
      email: uniqueEmail('prep-checkin'),
      name: `Prep CheckIn ${suffix}`,
    });
    const outsider = await apiRegisterAndVerify(request, {
      email: uniqueEmail('prep-outsider'),
      name: `Prep Outsider ${suffix}`,
    });

    const coOrgAuth = await apiLogin(request, coOrg.email, coOrg.password);
    const staffAuth = await apiLogin(request, gateStaff.email, gateStaff.password);
    const outsiderAuth = await apiLogin(request, outsider.email, outsider.password);

    for (const [userId, staffRole] of [
      [coOrgAuth.userId, 'co_organizer'],
      [staffAuth.userId, 'check_in_staff'],
    ] as const) {
      const assignRes = await request.post(`/api/v1/admin/events/${eventId}/staff`, {
        headers: adminAuth.headers,
        data: { user_id: userId, staff_role: staffRole },
      });
      expect(assignRes.ok()).toBeTruthy();
    }

    // 1. Authorization checks: check_in_staff & outsider blocked with 403; co_organizer can read templates (200) but not mutate (403).
    expect(
      (
        await request.get(`/api/v1/admin/events/${eventId}/prep-tasks`, {
          headers: staffAuth.headers,
        })
      ).status(),
    ).toBe(403);
    expect(
      (
        await request.get(`/api/v1/admin/events/${eventId}/prep-tasks`, {
          headers: outsiderAuth.headers,
        })
      ).status(),
    ).toBe(403);
    expect(
      (
        await request.get('/api/v1/admin/prep-templates', {
          headers: coOrgAuth.headers,
        })
      ).status(),
    ).toBe(200);
    expect(
      (
        await request.post('/api/v1/admin/prep-templates', {
          headers: coOrgAuth.headers,
          data: {
            name: `Forbidden CoOrg Template ${suffix}`,
            description: null,
            items: [
              {
                category: 'venue',
                title: 'Unauthorized item',
                notes: null,
                due_offset_days: -1,
                display_order: 10,
              },
            ],
          },
        })
      ).status(),
    ).toBe(403);

    const adminContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const coOrgContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const staffContext = await browser.newContext({ viewport: { width: 1440, height: 900 } });

    try {
      const adminPage = await adminContext.newPage();
      const coOrgPage = await coOrgContext.newPage();
      const staffPage = await staffContext.newPage();
      await Promise.all([
        attachCspAndErrorGuards(adminPage),
        attachCspAndErrorGuards(coOrgPage),
        attachCspAndErrorGuards(staffPage),
      ]);

      // 2. Check-in staff does NOT see Prep checklist tab in Event Detail.
      await loginViaUi(staffPage, gateStaff.email, gateStaff.password);
      await staffPage.goto(`/admin/events/${eventId}`);
      await expect(staffPage.getByRole('tab', { name: /Attendees/i })).toBeVisible();
      await expect(staffPage.getByRole('tab', { name: /Prep checklist/i })).toHaveCount(0);

      // 3. Admin opens Prep checklist tab and applies the seeded Standard In-Person AWS Meetup template.
      await loginViaUi(adminPage, E2E_ADMIN_EMAIL, E2E_ADMIN_PASSWORD);
      await adminPage.goto(`/admin/events/${eventId}?tab=prep-checklist`);
      const checklistHeading = adminPage.getByRole('heading', {
        name: 'Internal Event Prep Checklist',
        level: 2,
      });
      const progressBar = adminPage.getByRole('progressbar', { name: /Event prep completion/i });
      await expect(checklistHeading).toBeVisible();
      await expect(adminPage.getByText('No prep tasks yet', { exact: true })).toBeVisible();
      await expect(progressBar).toHaveCount(0);

      await adminPage.getByRole('button', { name: /Apply Standard AWS Meetup Template/i }).click();
      const applyDialog = adminPage.getByRole('dialog', { name: /Apply prep checklist template/i });
      await expect(applyDialog.getByText('15 tasks', { exact: true })).toBeVisible();
      await applyDialog.getByRole('button', { name: /Apply template/i }).click();
      await expect(checklistHeading).toBeVisible();

      const firstSeededTitle = 'Confirm venue booking, room layout, and seating capacity';
      const secondSeededTitle = 'Verify power strips, extension cords, and seating configuration';
      await expect(adminPage.getByText(firstSeededTitle)).toBeVisible();
      await expect(adminPage.getByText(/0 of 15 done \(0%\)/i)).toBeVisible();
      await expect(adminPage.getByText(/\d+ overdue/i)).toBeVisible();

      await expect(progressBar).toHaveAttribute('value', '0');
      await expect(progressBar).toHaveAttribute('max', '15');

      // Assign first task to co-organizer and mark another task skipped.
      await adminPage
        .getByLabel(`Assignee for ${firstSeededTitle}`)
        .selectOption(coOrgAuth.userId);
      await adminPage
        .getByLabel(`Status for ${secondSeededTitle}`)
        .selectOption('skipped');
      await expect(adminPage.getByText(/0 of 14 done \(0%\) · 1 skipped/i)).toBeVisible();

      // Add a custom overdue task cleanly via PrepTaskModal.
      const customOverdueTitle = `Inspect backup LTE hotspot ${suffix}`;
      await adminPage.getByRole('button', { name: /^Add task$/i }).click();
      const addDialog = adminPage.getByRole('dialog', { name: /Add prep task/i });
      await addDialog.getByLabel(/Task title/i).fill(customOverdueTitle);
      const dueLabelFor = await addDialog.locator('label:has-text("Due date & time")').getAttribute('for');
      expect(dueLabelFor).toBeTruthy();
      await fillDateTime(adminPage, dueLabelFor!, new Date(Date.now() - 2 * 24 * 60 * 60_000));
      await addDialog.getByRole('button', { name: /^Add task$/i }).click();
      await expect(adminPage.getByText(customOverdueTitle, { exact: true })).toBeVisible();

      // Switch layout to flat checklist order and test reorder + reload persistence.
      await adminPage.getByLabel(/Layout & ordering/i).selectOption('order');
      const moveUpBtn = adminPage.getByRole('button', {
        name: `Move ${customOverdueTitle} up`,
      });
      await moveUpBtn.focus();
      await moveUpBtn.press('Enter');
      await expect(adminPage.getByText(/0 of 15 done \(0%\) · 1 skipped/i)).toBeVisible();

      for (const width of [375, 768, 1440]) {
        await adminPage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(adminPage, `admin-prep-checklist-${width}px`);
      }
      await assertCleanPage(adminPage, 'admin-prep-checklist-tab');
      await adminPage.setViewportSize({ width: 1440, height: 900 });

      // 4. Assigned co-organizer accesses Prep checklist tab, completes assigned task, verifies progress & no Manage templates link.
      await loginViaUi(coOrgPage, coOrg.email, coOrg.password);
      await coOrgPage.goto(`/admin/events/${eventId}`);
      await coOrgPage.getByRole('tab', { name: /Prep checklist/i }).click();
      await expect(
        coOrgPage.getByRole('heading', { name: 'Internal Event Prep Checklist' }),
      ).toBeVisible();
      await expect(coOrgPage.getByRole('link', { name: /Manage templates/i })).toHaveCount(0);

      await coOrgPage
        .getByRole('checkbox', { name: `Mark '${firstSeededTitle}' as done` })
        .click();
      await expect(coOrgPage.getByText(/1 of 15 done/i)).toBeVisible();

      await coOrgPage.reload();
      await coOrgPage.getByRole('tab', { name: /Prep checklist/i }).click();
      await expect(coOrgPage.getByText(/1 of 15 done/i)).toBeVisible();

      // 5. Admin clones event with "Copy prep checklist (with shifted due dates)" checked by default.
      await adminPage.goto(`/admin/events/${eventId}`);
      await adminPage.getByRole('button', { name: /Duplicate event/i }).click();
      const cloneDialog = adminPage.getByRole('dialog', { name: /Duplicate event/i });
      const copyPrepCheckbox = cloneDialog.getByRole('checkbox', {
        name: /Copy prep checklist \(with shifted due dates\)/i,
      });
      await expect(copyPrepCheckbox).toBeChecked();

      const futureCloneStart = new Date(Date.now() + 45 * 24 * 60 * 60_000);
      await fillDateTime(adminPage, 'clone-ev-starts-at', futureCloneStart);
      await cloneDialog.getByRole('button', { name: /Create copy/i }).click();

      await adminPage.waitForURL(/\/admin\/events\/[^/]+\/edit$/);
      const clonedEventId = adminPage.url().match(/\/admin\/events\/([^/]+)\/edit$/)?.[1];
      expect(clonedEventId).toBeTruthy();

      await adminPage.goto(`/admin/events/${clonedEventId}?tab=prep-checklist`);
      await expect(adminPage.getByText(/0 of 16 done \(0%\)/i)).toBeVisible();
      await expect(adminPage.getByText(firstSeededTitle, { exact: true })).toBeVisible();
      await expect(adminPage.getByText(customOverdueTitle, { exact: true })).toBeVisible();

      // 6. Global admin manages reusable prep templates page (create, archive, show archived, restore).
      await adminPage.goto('/admin/events');
      await adminPage.getByRole('link', { name: 'Prep templates' }).click();
      await adminPage.waitForURL(/\/admin\/events\/prep-templates$/);
      await expect(
        adminPage.getByRole('heading', { name: 'Prep checklist templates' }),
      ).toBeVisible();
      await expect(adminPage.getByText('Standard In-Person AWS Meetup')).toBeVisible();

      const customTemplateName = `E2E Lightning Talk ${suffix}`;
      await adminPage.getByRole('button', { name: /^New template$/i }).click();
      const tplDialog = adminPage.getByRole('dialog', { name: /New prep template/i });
      await tplDialog.getByLabel(/Template name/i).fill(customTemplateName);
      await tplDialog.getByLabel(/^Title/i).fill('Lock 5-minute timer & slide clicker');
      await tplDialog.getByLabel(/Due offset \(days relative to start\)/i).fill('-3');
      await tplDialog.getByRole('button', { name: /Save template/i }).click();

      await expect(adminPage.getByRole('heading', { name: customTemplateName })).toBeVisible();
      await assertCleanPage(adminPage, 'admin-prep-templates-page');
      for (const width of [375, 768, 1440]) {
        await adminPage.setViewportSize({ width, height: 844 });
        await assertNoHorizontalOverflow(adminPage, `admin-prep-templates-${width}px`);
      }

      // Archive the newly created template and verify Include archived reveals it.
      const card = adminPage.locator('li', { hasText: customTemplateName });
      await card.getByRole('button', { name: /^Archive$/i }).click();
      await expect(adminPage.getByRole('heading', { name: customTemplateName })).toHaveCount(0);

      await adminPage.getByRole('checkbox', { name: /Include archived templates/i }).click();
      await expect(adminPage.getByRole('heading', { name: customTemplateName })).toBeVisible();
      await adminPage
        .locator('li', { hasText: customTemplateName })
        .getByRole('button', { name: /^Restore$/i })
        .click();
    } finally {
      await adminContext.close();
      await coOrgContext.close();
      await staffContext.close();
    }
  });
});
