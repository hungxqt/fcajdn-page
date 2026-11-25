import http from 'k6/http';
import { check, sleep } from 'k6';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const ATTENDEE_COUNT = Number(__ENV.ATTENDEE_COUNT || 100);
const ATTENDEE_PASSWORD = __ENV.ATTENDEE_PASSWORD || 'LoadTestPass123!';
const EMAIL_PREFIX = __ENV.EMAIL_PREFIX || 'loadtest-attendee-';
const EMAIL_DOMAIN = __ENV.EMAIL_DOMAIN || 'example.test';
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
    'http_req_status{endpoint:auth_bootstrap}': ['rate==0'], // placeholder overridden by custom checks
    'http_req_duration{endpoint:auth_bootstrap}': ['p(95)<500', 'p(99)<1500'],
    'http_req_duration{endpoint:auth_login}': ['p(95)<1500', 'p(99)<3000'],
  },
};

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

  let bootBody = {};
  try {
    bootBody = bootRes.json() || {};
  } catch (_) {
    bootBody = {};
  }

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
        'X-CSRF-Token': bootBody.csrf_token,
        'X-Login-Attempt-Id': attemptId,
      },
      tags: { endpoint: 'auth_login' },
    },
  );

  let loginBody = {};
  try {
    loginBody = loginRes.json() || {};
  } catch (_) {
    loginBody = {};
  }

  check(loginRes, {
    'login not 429 under shared NAT burst': (r) => r.status !== 429,
    'login reaches auth handler (200 or 401 if fixture absent)': (r) =>
      r.status === 200 || r.status === 401,
    'login 200 returns authenticated + session csrf': () =>
      loginRes.status !== 200 ||
      (loginBody.status === 'authenticated' &&
        typeof loginBody.csrf_token === 'string' &&
        loginBody.csrf_token.startsWith('a.')),
  });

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
            'X-CSRF-Token': bootBody.csrf_token,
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
