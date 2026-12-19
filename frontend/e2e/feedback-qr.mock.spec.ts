import { mkdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

const eventId = 'ev-qr';
const publicPath = `/events/${eventId}`;
const adminPath = `/admin/events/${eventId}`;
const feedbackPresenter = `${adminPath}/feedback/present`;
const longTitle = 'Cloud Architecture Workshop: Hands-on Practice with Production Infrastructure, Continuous Delivery, Service Observability and Incident Response Plans.';
const event = {
  id: eventId,
  title: 'Cloud Workshop',
  description: 'Practice cloud architecture.',
  status: 'completed',
  starts_at: new Date(Date.now() - 86_400_000).toISOString(),
  ends_at: new Date(Date.now() - 43_200_000).toISOString(),
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Main Hall', venue_address: null, online_url: null },
  capacity: 60,
  registered_count: 40,
  seats_remaining: 20,
  registration_closes_at: null,
  speaker_application_window: { enabled: false, closes_at: null, is_open: false },
  viewer: null,
};
const emptyList = { data: [], meta: { page: 1, page_size: 20, total_pages: 1, total_items: 0 } };
const feedbackQr = { name: 'Event feedback QR code' };

type MockAccess = 'admin' | 'organizer' | 'other-organizer' | 'member' | 'guest';

async function mockApi(page: Page, access: MockAccess = 'admin', title = event.title) {
  const origin = new URL(test.info().project.use.baseURL!).origin;
  const requests: string[] = [];
  const user = access === 'guest' ? null : {
    id: 'user-qr',
    email: 'user@example.test',
    name: 'Cloud Member',
    role: access === 'admin' ? 'admin' : 'user',
    status: 'active',
    email_verified: true,
    mfa_enabled: true,
  };

  await page.route('**/*', async (route) => {
    const { origin: targetOrigin, pathname } = new URL(route.request().url());
    if (targetOrigin !== origin) return route.abort();
    if (!pathname.startsWith('/api/v1/')) return route.continue();
    requests.push(pathname);
    switch (pathname) {
      case '/api/v1/auth/bootstrap':
        return route.fulfill({ json: { authenticated: Boolean(user), user, csrf_token: 'mock-csrf' } });
      case '/api/v1/me':
        return user ? route.fulfill({ json: user }) : route.fulfill({ status: 401, json: {} });
      case '/api/v1/me/staff-events':
        return route.fulfill({
          json: {
            ...emptyList,
            data: access === 'organizer' || access === 'other-organizer'
              ? [{ id: access === 'organizer' ? eventId : 'other-event', staff_role: 'co_organizer' }]
              : [],
          },
        });
      case `/api/v1${publicPath}`:
        return route.fulfill({
          json: { ...event, title, viewer: access === 'organizer' ? { staff_role: 'co_organizer' } : null },
        });
      case `/api/v1${adminPath}`:
        return route.fulfill({ json: { ...event, title } });
      case `/api/v1${adminPath}/polls`:
        return route.fulfill({
          json: {
            event_id: eventId,
            event_title: title,
            event_status: 'published',
            polls: ['First live poll', 'Second live poll'].map((question, index) => ({
              id: `poll-${index + 1}`,
              question,
              status: 'open',
              poll_kind: 'poll',
              participation_rate_pct: 10,
              total_voters: 1,
              options: [{ id: 'option-a', label: 'AWS', vote_count: 1, vote_pct: 100 }],
            })),
          },
        });
      case `/api/v1${adminPath}/feedback-summary`:
        return route.fulfill({
          json: {
            event_id: eventId,
            registered_attendee_count: 40,
            overall: {
              rating_count: 0,
              average_rating: null,
              distribution: { '1': 0, '2': 0, '3': 0, '4': 0, '5': 0 },
            },
            sessions: [],
          },
        });
      case `/api/v1${publicPath}/photos`:
      case `/api/v1${publicPath}/venue-map`:
        return route.fulfill({ status: 404, json: {} });
      default:
        return route.fulfill({ json: emptyList });
    }
  });
  return requests;
}

async function tabTo(page: Page, control: Locator) {
  for (let index = 0; index < 16; index += 1) {
    await page.keyboard.press('Tab');
    if (await control.evaluate((element) => element === document.activeElement)) break;
  }
  await expect(control).toBeFocused();
  await expect(control).toHaveCSS('outline-style', 'solid');
  await expect(control).toHaveCSS('outline-width', '2px');
  await expect(control).toHaveCSS('outline-color', 'rgb(255, 255, 255)');
}

async function screenshot(page: Page, name: string) {
  const directory = process.env.FEEDBACK_QR_SCREENSHOTS;
  if (!directory) return;
  await mkdir(directory, { recursive: true });
  await page.screenshot({ path: join(directory, `${name}.png`), fullPage: true, animations: 'disabled' });
}

async function expectNoHorizontalOverflow(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
}

for (const viewport of [{ width: 390, height: 812 }, { width: 1280, height: 720 }]) {
  const dimensions = `${viewport.width}x${viewport.height}`;

  test(`keeps the standalone QR in view at ${dimensions} with a 150-character title`, async ({ page }) => {
    expect(longTitle).toHaveLength(150);
    await page.setViewportSize(viewport);
    const requests = await mockApi(page, 'admin', longTitle);
    await page.goto(feedbackPresenter);

    const qr = page.getByRole('img', feedbackQr);
    await expect(page.getByRole('heading', { name: longTitle, exact: true })).toBeVisible();
    await expect(qr).toBeInViewport({ ratio: 1 });
    const bounds = (await qr.boundingBox())!;
    expect(bounds.x).toBeGreaterThanOrEqual(20);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(viewport.width - 20);
    expect(bounds.y + bounds.height).toBeLessThanOrEqual(viewport.height);
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
    await expect(page.locator('code').filter({ hasText: `${publicPath}#feedback` })).toBeVisible();
    await expect(page.locator('nav')).toHaveCount(0);
    expect(requests.some((path) => path.endsWith('/polls'))).toBe(false);
    await expectNoHorizontalOverflow(page);

    await tabTo(page, page.getByRole('link', { name: 'Exit' }));
    await tabTo(page, page.getByRole('button', { name: 'Full screen' }));
    await screenshot(page, `feedback-presenter-${dimensions}`);
    await page.keyboard.press('Enter');
    await expect(page.getByRole('button', { name: 'Exit full screen' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('button', { name: 'Full screen' })).toBeFocused();
  });

  test(`operates the poll QR destination with the keyboard at ${dimensions}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await mockApi(page);
    await page.goto(`${adminPath}/live-polls/present?pollId=poll-2`);

    const heading = page.getByRole('heading', { name: 'Second live poll' });
    const switcher = page.getByRole('group', { name: 'QR destination' });
    const poll = switcher.getByRole('button', { name: 'Poll' });
    const feedback = switcher.getByRole('button', { name: 'Feedback' });

    await expect(heading).toBeVisible();
    await expect(poll).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByRole('img', { name: 'Live poll QR code' })).toBeVisible();
    await tabTo(page, page.getByRole('link', { name: 'Exit', exact: true }));
    await tabTo(page, page.getByRole('button', { name: 'Full screen (F)', exact: true }));
    await tabTo(page, poll);
    await tabTo(page, feedback);
    await page.keyboard.press('Enter');
    await expect(feedback).toHaveAttribute('aria-pressed', 'true');
    await expect(feedback.locator('svg')).toHaveCSS('visibility', 'visible');
    await expect(poll.locator('svg')).toHaveCSS('visibility', 'hidden');
    await expect(page.getByRole('img', feedbackQr)).toBeVisible();
    await expect(page.getByText(`${publicPath}#feedback`, { exact: true })).toBeVisible();
    await expect(heading).toBeVisible();
    await expect(page).toHaveURL(/pollId=poll-2$/);
    await expectNoHorizontalOverflow(page);
    await screenshot(page, `poll-presenter-feedback-${dimensions}`);

    await page.keyboard.press('Shift+Tab');
    await expect(poll).toBeFocused();
    await page.keyboard.press('Space');
    await expect(poll).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByRole('img', { name: 'Live poll QR code' })).toBeVisible();
    await expect(heading).toBeVisible();
  });

  test(`exposes the independent SVG and copy actions in admin at ${dimensions}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await mockApi(page);
    await page.addInitScript(() => {
      Object.defineProperty(navigator.clipboard, 'writeText', {
        value: (url: string) => {
          document.documentElement.dataset.copiedUrl = url;
          return Promise.resolve();
        },
      });
    });
    await page.goto(`${adminPath}?tab=feedback`);
    const url = `${new URL(page.url()).origin}${publicPath}#feedback`;
    await expect(page.getByRole('img', feedbackQr)).toBeVisible();
    await expect(page.getByRole('link', { name: url })).toHaveAttribute('href', `${publicPath}#feedback`);
    await expect(page.getByRole('link', { name: 'Open presenter' })).toHaveAttribute('href', feedbackPresenter);
    await page.getByRole('button', { name: 'Copy link' }).click();
    await expect(page.getByText('Feedback link copied.')).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-copied-url', url);

    const download = page.waitForEvent('download');
    await page.getByRole('button', { name: 'Download SVG' }).click();
    const file = await download;
    expect(file.suggestedFilename()).toBe(`event-${eventId}-feedback-qr.svg`);
    const svg = await readFile((await file.path())!, 'utf8');
    expect(svg).toContain('<svg xmlns="http://www.w3.org/2000/svg"');
    expect(svg).toContain('width="1024"');
    expect(svg).toContain('<path');
    await screenshot(page, `admin-feedback-qr-${dimensions}`);
  });
}

test('a guest QR scan reaches the feedback notice with a safe sign-in return path', async ({ page }) => {
  await mockApi(page, 'guest');
  await page.goto(`${publicPath}#feedback`);
  const section = page.getByRole('region', { name: 'Event feedback' });
  const signIn = section.getByRole('link', { name: 'Sign in' });
  await expect(signIn).toBeInViewport();
  const next = new URL((await signIn.getAttribute('href'))!, page.url()).searchParams.get('next');
  expect(next).toBe(`${publicPath}?feedback=1`);
  await page.goto(next!);
  await expect(page).toHaveURL(new RegExp(`${publicPath}#feedback$`));
  await expect(signIn).toBeInViewport();
});

for (const access of ['organizer', 'other-organizer', 'member', 'guest'] as const) {
  test(`enforces standalone feedback presenter access for ${access}`, async ({ page }) => {
    await mockApi(page, access);
    await page.goto(feedbackPresenter);
    if (access === 'organizer') {
      await expect(page.getByRole('img', feedbackQr)).toBeVisible();
      await expect(page.getByRole('link', { name: 'Exit' })).toHaveAttribute('href', '/me/staff-events');
    } else {
      if (access === 'guest') {
        await expect(page).toHaveURL(/\/login$/);
      } else if (access === 'other-organizer') {
        await expect(page.getByText(/Only organizers assigned to this event/)).toBeVisible();
      } else {
        await expect(page.getByText(/only available to admins and assigned event staff/)).toBeVisible();
      }
      await expect(page.getByRole('img', feedbackQr)).toHaveCount(0);
    }
  });
}
