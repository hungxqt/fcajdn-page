import http from 'k6/http';
import crypto from 'k6/crypto';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const ORIGIN = __ENV.ORIGIN || BASE_URL;
const COOKIE_NAME = __ENV.SESSION_COOKIE_NAME || '__Host-eh_session';
const CSRF_SECRET = __ENV.CSRF_SECRET;
const ADMIN_PID = '00000000-0000-4000-8200-000000000001';

if (!CSRF_SECRET) {
  throw new Error('CSRF_SECRET environment variable is required');
}

const status200 = new Counter('status_200');
const status409 = new Counter('status_409');
const status5xx = new Counter('status_5xx');
const statusOther = new Counter('status_other');

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    contended_speaker_10: {
      executor: 'per-vu-iterations',
      vus: 10,
      iterations: 1,
      maxDuration: '30s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    status_200: ['count==5'],
    status_409: ['count==5'],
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
  const subPid = `00000000-0000-4000-b300-${padded}`;

  const res = http.post(
    `${BASE_URL}/api/v1/admin/speaker-submissions/${subPid}/approve`,
    JSON.stringify({ review_note: 'Load test concurrent approval' }),
    {
      headers: authHeaders(ADMIN_PID),
      responseCallback: http.expectedStatuses(200, 409),
    }
  );

  if (res.status === 200) {
    status200.add(1);
  } else if (res.status === 409) {
    status409.add(1);
  } else if (res.status >= 500) {
    status5xx.add(1);
  } else {
    statusOther.add(1);
  }

  check(res, {
    '200 approved or 409 speaker_limit_reached': (r) =>
      (r.status === 200 && r.json('status') === 'approved') ||
      (r.status === 409 && r.json('error') === 'speaker_limit_reached'),
  });
}
