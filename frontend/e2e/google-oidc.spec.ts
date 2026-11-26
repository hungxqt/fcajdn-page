import http from 'node:http';
import crypto from 'node:crypto';
import { expect, test } from '@playwright/test';
import {
  BASE_URL,
  assertCleanPage,
  attachCspAndErrorGuards,
} from './helpers';

function b64u(buf: Buffer | string): string {
  const raw = typeof buf === 'string' ? Buffer.from(buf, 'utf8') : buf;
  return raw.toString('base64url');
}

function startEphemeralNodeOidcServer(port: number, email: string, sub: string) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('rsa', {
    modulusLength: 2048,
  });
  const jwk = publicKey.export({ format: 'jwk' }) as { n: string; e: string };
  const issuer = `http://127.0.0.1:${port}`;
  const codes = new Map<string, { challenge: string; redirectUri: string; nonce: string }>();

  const server = http.createServer((req, res) => {
    const reqUrl = new URL(req.url ?? '/', issuer);
    if (req.method === 'GET' && reqUrl.pathname === '/.well-known/openid-configuration') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(
        JSON.stringify({
          issuer,
          authorization_endpoint: `${issuer}/authorize`,
          token_endpoint: `${issuer}/token`,
          jwks_uri: `${issuer}/jwks`,
          response_types_supported: ['code'],
          subject_types_supported: ['public'],
          id_token_signing_alg_values_supported: ['RS256'],
        }),
      );
      return;
    }

    if (req.method === 'GET' && reqUrl.pathname === '/jwks') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(
        JSON.stringify({
          keys: [{ kty: 'RSA', use: 'sig', alg: 'RS256', kid: 'e2e-k1', n: jwk.n, e: jwk.e }],
        }),
      );
      return;
    }

    if (req.method === 'GET' && reqUrl.pathname === '/authorize') {
      const redirectUri = reqUrl.searchParams.get('redirect_uri') ?? '';
      const state = reqUrl.searchParams.get('state') ?? '';
      const challenge = reqUrl.searchParams.get('code_challenge') ?? '';
      const nonce = reqUrl.searchParams.get('nonce') ?? '';
      const code = `e2e-code-${crypto.randomBytes(12).toString('hex')}`;
      codes.set(code, { challenge, redirectUri, nonce });

      const target = new URL(redirectUri);
      target.searchParams.set('code', code);
      target.searchParams.set('state', state);
      res.writeHead(302, { Location: target.toString() });
      res.end();
      return;
    }

    if (req.method === 'POST' && reqUrl.pathname === '/token') {
      const chunks: Buffer[] = [];
      req.on('data', (c: Buffer) => chunks.push(c));
      req.on('end', () => {
        const body = new URLSearchParams(Buffer.concat(chunks).toString('utf8'));
        const code = body.get('code') ?? '';
        const verifier = body.get('code_verifier') ?? '';
        const redirectUri = body.get('redirect_uri') ?? '';
        const entry = codes.get(code);
        codes.delete(code);
        if (!entry || entry.redirectUri !== redirectUri) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ error: 'invalid_grant' }));
          return;
        }
        const computedChallenge = crypto
          .createHash('sha256')
          .update(verifier)
          .digest()
          .toString('base64url');
        if (computedChallenge !== entry.challenge) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ error: 'invalid_grant' }));
          return;
        }

        const now = Math.floor(Date.now() / 1000);
        const headerB64 = b64u(JSON.stringify({ alg: 'RS256', typ: 'JWT', kid: 'e2e-k1' }));
        const claimsB64 = b64u(
          JSON.stringify({
            iss: issuer,
            sub,
            aud: 'test-google-client-id',
            nonce: entry.nonce,
            email,
            email_verified: true,
            name: 'E2E Google Member',
            iat: now,
            exp: now + 600,
            auth_time: now,
          }),
        );
        const signingInput = `${headerB64}.${claimsB64}`;
        const sig = crypto.sign('RSA-SHA256', Buffer.from(signingInput, 'utf8'), privateKey);
        const idToken = `${signingInput}.${sig.toString('base64url')}`;

        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(
          JSON.stringify({
            access_token: 'e2e-mock-access-token',
            token_type: 'Bearer',
            expires_in: 3600,
            id_token: idToken,
          }),
        );
      });
      return;
    }

    res.writeHead(404).end();
  });

  return new Promise<{ close: () => Promise<void> }>((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () => {
      resolve({
        close: () => new Promise<void>((resClose) => server.close(() => resClose())),
      });
    });
  });
}

test.describe('Public Privacy/Terms pages & Google OIDC browser integration', () => {
  test('renders public Privacy Policy and Terms of Service routes, footer links, and legacy redirects with zero CSP violations', async ({
    browser,
  }) => {
    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);

    for (const [route, expectedHeading] of [
      ['/privacy', 'Privacy Policy'],
      ['/terms', 'Terms of Service'],
    ] as const) {
      await page.goto(route);
      await expect(page.getByRole('heading', { level: 1, name: expectedHeading })).toBeVisible();
      await assertCleanPage(page, route);
    }

    await page.goto('/privacy-policy');
    await page.waitForURL((u) => u.pathname === '/privacy');
    await page.goto('/terms-of-service');
    await page.waitForURL((u) => u.pathname === '/terms');

    await page.goto('/events');
    const footer = page.getByRole('contentinfo');
    await expect(footer.getByRole('link', { name: 'Privacy Policy' })).toHaveAttribute(
      'href',
      '/privacy',
    );
    await expect(footer.getByRole('link', { name: 'Terms of Service' })).toHaveAttribute(
      'href',
      '/terms',
    );
    await assertCleanPage(page, '/events-legal-footer');

    await ctx.close();
  });

  test('executes fail-closed feature flag check or full Google OIDC sign-in -> password set -> Google unlink flow in browser', async ({
    browser,
  }) => {
    const bootRes = await fetch(`${BASE_URL}/api/v1/auth/bootstrap`);
    expect(bootRes.ok).toBeTruthy();
    const boot = (await bootRes.json()) as { google_oauth_enabled?: boolean };
    const oidcPort = Number(process.env.E2E_GOOGLE_MOCK_OIDC_PORT || '0');

    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    await attachCspAndErrorGuards(page);

    if (!boot.google_oauth_enabled || oidcPort <= 0) {
      await page.goto('/login');
      await expect(page.locator('#login-email')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Continue with Google' })).toHaveCount(0);
      await assertCleanPage(page, '/login-google-disabled');
      await ctx.close();
      return;
    }

    const email = `e2e-google-${Date.now()}@gmail.com`;
    const sub = `e2e-google-sub-${Date.now()}`;
    const mockIdp = await startEphemeralNodeOidcServer(oidcPort, email, sub);

    try {
      await page.goto('/login');
      const googleBtn = page.getByRole('button', { name: 'Continue with Google' });
      await expect(googleBtn).toBeVisible();
      await googleBtn.click();

      // Browser redirects through mock IdP -> /api/v1/auth/oauth/google/callback -> /events.
      await page.waitForURL((u) => u.origin === new URL(BASE_URL).origin && u.pathname === '/events');
      await assertCleanPage(page, '/events-after-google-login');

      const storageCounts = await page.evaluate(() => ({
        local: window.localStorage.length,
        session: window.sessionStorage.length,
      }));
      expect(storageCounts.local).toBe(0);
      expect(storageCounts.session).toBe(0);

      // Account settings shows passwordless status + linked Google account, allowing password setup and step-up unlink.
      await page.goto('/settings/notifications');
      await expect(page.getByText('Passwordless account')).toBeVisible();
      await expect(
        page.getByRole('complementary', { name: 'Account summary' }).getByText(email),
      ).toBeVisible();

      await page.locator('#set-initial-password').fill('E2eGoogleStrongPass123!');
      await page.locator('#set-initial-password-confirm').fill('E2eGoogleStrongPass123!');
      await page.getByRole('button', { name: 'Set local password' }).click();

      // Unified step-up prompts for fresh Google re-authentication (`prompt=login&max_age=0`) first.
      await expect(page.getByRole('heading', { name: 'Verify your identity' })).toBeVisible();
      await page.getByRole('button', { name: /Re-authenticate with Google/i }).click();
      await expect(page.getByText(/Google re-authentication succeeded/i)).toBeVisible({
        timeout: 15_000,
      });

      // Re-submit now that the HttpOnly step-up cookie is active in the browser jar.
      await page.locator('#set-initial-password').fill('E2eGoogleStrongPass123!');
      await page.locator('#set-initial-password-confirm').fill('E2eGoogleStrongPass123!');
      await page.getByRole('button', { name: 'Set local password' }).click();
      await expect(page.getByText(/Local password added/i)).toBeVisible();

      // Now Google Sign-In can be safely unlinked after unified password step-up modal.
      await page.getByRole('button', { name: 'Unlink Google' }).click();
      await page.getByRole('button', { name: 'Confirm unlink' }).click();
      await expect(page.getByRole('heading', { name: 'Verify your identity' })).toBeVisible();
      await page.locator('#step-up-current-password').fill('E2eGoogleStrongPass123!');
      await page.getByRole('button', { name: 'Confirm password' }).click();

      await expect(page.getByText(/Google Sign-In has been unlinked/i)).toBeVisible();
      await assertCleanPage(page, '/settings/notifications-after-google-unlink');
    } finally {
      await mockIdp.close();
      await ctx.close();
    }
  });
});
