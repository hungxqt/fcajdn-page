// With seeded attendee accounts, require a successful login and authenticated CSRF probe for each VU:
// REQUIRE_LOGIN=1 ATTENDEE_COUNT=1 BASE_URL=https://staging.example.test k6 run deploy/loadtest/auth_shared_nat.js
// Set EMAIL_PREFIX, EMAIL_DOMAIN and ATTENDEE_PASSWORD to match the seeded accounts.
import http from 'k6/http';
import { check, sleep } from 'k6';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const ORIGIN = __ENV.ORIGIN || BASE_URL;
const ATTENDEE_COUNT = Number(__ENV.ATTENDEE_COUNT || 100);
const ATTENDEE_PASSWORD = __ENV.ATTENDEE_PASSWORD || 'LoadTestPass123!';
const EMAIL_PREFIX = __ENV.EMAIL_PREFIX || 'loadtest-attendee-';
const EMAIL_DOMAIN = __ENV.EMAIL_DOMAIN || 'example.test';
const REQUIRE_LOGIN = __ENV.REQUIRE_LOGIN === '1';
const VERIFY_BRUTE_FORCE = __ENV.VERIFY_BRUTE_FORCE === 'true';

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    shared_nat_venue_login: {
      executor: 'per-vu-iterations',
      vus: ATTENDEE_COUNT,
      iterations: 1,
      maxDuration: '60s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    'http_req_duration{endpoint:auth_bootstrap}': ['p(95)<500', 'p(99)<1500'],
    'http_req_duration{endpoint:auth_login}': ['p(95)<1500', 'p(99)<3000'],
  },
};

function readJson(response) {
  try {
    return response.json() || {};
  } catch (_) {
    return {};
  }
}

export default function () {
  // Stagger slightly (0-400ms) across VU startup like attendees scanning a conference QR code.
  sleep(Math.random() * 0.4);

  const jar = http.cookieJar();
  const attemptId = `loadtest-vu-${__VU}-${Date.now()}`;
  const email = `${EMAIL_PREFIX}${__VU}@${EMAIL_DOMAIN}`;

  const bootRes = http.get(`${BASE_URL}/api/v1/auth/bootstrap`, {
    jar,
    tags: { endpoint: 'auth_bootstrap' },
  });

  const bootBody = readJson(bootRes);

  check(bootRes, {
    'bootstrap HTTP 200 (never 429 on 100-attendee burst)': (r) => r.status === 200,
    'bootstrap cache-control no-store': (r) =>
      String(r.headers['Cache-Control'] || r.headers['cache-control'] || '').includes('no-store'),
    'bootstrap returns guest + pre-auth csrf token': () =>
      bootBody.authenticated === false &&
      typeof bootBody.csrf_token === 'string' &&
      bootBody.csrf_token.startsWith('p.'),
  });

  if (bootRes.status !== 200 || !bootBody.csrf_token) {
    return;
  }

  // Second bootstrap call reuses the existing pre-auth cookie cleanly without rotating it.
  const reuseRes = http.get(`${BASE_URL}/api/v1/auth/bootstrap`, {
    jar,
    tags: { endpoint: 'auth_bootstrap_reuse' },
  });
  check(reuseRes, {
    'second bootstrap returns 200': (r) => r.status === 200,
  });

  sleep(0.05 + Math.random() * 0.15);

  const loginRes = http.post(
    `${BASE_URL}/api/v1/auth/login`,
    JSON.stringify({ email, password: ATTENDEE_PASSWORD }),
    {
      jar,
      headers: {
        'Content-Type': 'application/json',
        Origin: ORIGIN,
        'X-CSRF-Token': bootBody.csrf_token,
        'X-Login-Attempt-Id': attemptId,
      },
      tags: { endpoint: 'auth_login' },
    },
  );

  const loginBody = readJson(loginRes);
  const authenticated = loginRes.status === 200 &&
    loginBody.status === 'authenticated' &&
    typeof loginBody.csrf_token === 'string' &&
    loginBody.csrf_token.startsWith('a.');

  check(loginRes, {
    'login not 429 under shared NAT burst': (r) => r.status !== 429,
    'login reaches auth handler with expected status': (r) =>
      r.status === 200 || (!REQUIRE_LOGIN && r.status === 401),
    'login 200 returns authenticated + session csrf': () =>
      loginRes.status !== 200 || authenticated,
  });

  if (REQUIRE_LOGIN && authenticated) {
    // An invalid name reaches request validation only after session and CSRF checks.
    // Validation rejects it without modifying the seeded user.
    const probeRes = http.patch(
      `${BASE_URL}/api/v1/me`,
      JSON.stringify({ name: '' }),
      {
        jar,
        headers: {
          'Content-Type': 'application/json',
          Origin: ORIGIN,
          'X-CSRF-Token': loginBody.csrf_token,
        },
        tags: { endpoint: 'auth_session_probe' },
      },
    );
    check(probeRes, {
      'session cookie and CSRF let the probe reach validation': (r) =>
        r.status === 400 && readJson(r).error === 'validation_failed',
    });
  }

  if (VERIFY_BRUTE_FORCE && __VU === 1) {
    const target = `${EMAIL_PREFIX}brute@example.test`;
    let saw429 = false;
    for (let i = 0; i < 6; i += 1) {
      const bfRes = http.post(
        `${BASE_URL}/api/v1/auth/login`,
        JSON.stringify({ email: target, password: 'WrongPassword!' }),
        {
          jar,
          headers: {
            'Content-Type': 'application/json',
            Origin: ORIGIN,
            'X-CSRF-Token': authenticated ? loginBody.csrf_token : bootBody.csrf_token,
          },
          tags: { endpoint: 'auth_brute_force_probe' },
        },
      );
      if (bfRes.status === 429) {
        saw429 = true;
        break;
      }
    }
    check(null, {
      'single-email brute force still triggers 429': () => saw429,
    });
  }
}
