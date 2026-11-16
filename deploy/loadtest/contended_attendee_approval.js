import http from 'k6/http';
import crypto from 'k6/crypto';
import encoding from 'k6/encoding';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

// V55 / TC-CON-07: Two Admins concurrently approving 50 pending attendee applications on cap=25.
const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const JWT_SECRET = __ENV.JWT_SECRET;
const ADMIN_PIDS = [
  '00000000-0000-4000-8200-000000000001',
  '00000000-0000-4000-8200-000000000002',
];

if (!JWT_SECRET) {
  throw new Error('JWT_SECRET environment variable is required');
}

const KEY_BYTES = encoding.b64decode(JWT_SECRET, 'std');

const status200 = new Counter('status_200');
const status409 = new Counter('status_409');
const status5xx = new Counter('status_5xx');
const statusOther = new Counter('status_other');

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    contended_attendee_50: {
      executor: 'per-vu-iterations',
      vus: 50,
      iterations: 1,
      maxDuration: '30s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    status_200: ['count==25'],
    status_409: ['count==25'],
    status_5xx: ['count==0'],
    status_other: ['count==0'],
    http_req_duration: ['p(95)<500'],
  },
};

function signJwt(pid) {
  const header = encoding.b64encode(JSON.stringify({ typ: 'JWT', alg: 'HS512' }), 'rawurl');
  const exp = Math.floor(Date.now() / 1000) + 3600;
  const payload = encoding.b64encode(JSON.stringify({ pid: pid, exp: exp, tv: 0 }), 'rawurl');
  const signingInput = `${header}.${payload}`;
  const sig = crypto.hmac('sha512', KEY_BYTES, signingInput, 'base64rawurl');
  return `${signingInput}.${sig}`;
}

export default function () {
  const padded = ('000000000000' + __VU).slice(-12);
  const regPid = `00000000-0000-4000-a500-${padded}`;
  const adminPid = ADMIN_PIDS[__VU % ADMIN_PIDS.length];
  const token = signJwt(adminPid);

  const res = http.post(
    `${BASE_URL}/api/v1/admin/registrations/${regPid}/approve`,
    JSON.stringify({ review_note: 'Load test concurrent attendee approval' }),
    {
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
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
    '200 registered or 409 event_full': (r) =>
      (r.status === 200 && r.json('status') === 'registered') ||
      (r.status === 409 && r.json('error') === 'event_full'),
  });
}
