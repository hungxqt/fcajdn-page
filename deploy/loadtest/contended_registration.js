import http from 'k6/http';
import crypto from 'k6/crypto';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const ORIGIN = __ENV.ORIGIN || BASE_URL;
const COOKIE_NAME = __ENV.SESSION_COOKIE_NAME || '__Host-eh_session';
const CSRF_SECRET = __ENV.CSRF_SECRET;
const EVENT_PID = '00000000-0000-4000-9000-000000000001';

if (!CSRF_SECRET) {
  throw new Error('CSRF_SECRET environment variable is required');
}

const status201 = new Counter('status_201');
const status409 = new Counter('status_409');
const status5xx = new Counter('status_5xx');
const statusOther = new Counter('status_other');

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    contended_50: {
      executor: 'per-vu-iterations',
      vus: 50,
      iterations: 1,
      maxDuration: '30s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    // v1.4 (TC-CON-06): 50 pending applications without holding seats on capacity=25.
    status_201: ['count==50'],
    status_409: ['count==0'],
    status_5xx: ['count==0'],
    status_other: ['count==0'],
    http_req_duration: ['p(95)<500'],
  },
};

function authHeaders(userPid) {
  const sessionPid = `00000000-0000-4000-a${userPid.slice(20)}`;
  const ts = Math.floor(Date.now() / 1000);
  const salt = 'loadtest0123456789';
  const sig = crypto.hmac('sha256', CSRF_SECRET, `a:${sessionPid}:${ts}:${salt}`, 'base64rawurl');
  return {
    Cookie: `${COOKIE_NAME}=loadtest-session-${userPid}`,
    Origin: ORIGIN,
    'X-CSRF-Token': `a.${ts}.${salt}.${sig}`,
    'Content-Type': 'application/json',
  };
}

export default function () {
  const padded = ('000000000000' + __VU).slice(-12);
  const pid = `00000000-0000-4000-8000-${padded}`;

  const res = http.post(
    `${BASE_URL}/api/v1/events/${EVENT_PID}/registrations`,
    JSON.stringify({ reason: `Load test application from user ${__VU}: verifying non-blocking pending queue.` }),
    {
      headers: authHeaders(pid),
      responseCallback: http.expectedStatuses(201),
    }
  );

  if (res.status === 201) {
    status201.add(1);
  } else if (res.status === 409) {
    status409.add(1);
  } else if (res.status >= 500) {
    status5xx.add(1);
  } else {
    statusOther.add(1);
  }

  check(res, {
    '201 pending without seat hold': (r) =>
      r.status === 201 &&
      r.json('status') === 'pending' &&
      r.json('registered_at') === null,
  });
}
