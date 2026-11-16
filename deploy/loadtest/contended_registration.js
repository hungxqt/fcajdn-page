import http from 'k6/http';
import crypto from 'k6/crypto';
import encoding from 'k6/encoding';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const JWT_SECRET = __ENV.JWT_SECRET;
const EVENT_PID = '00000000-0000-4000-9000-000000000001';

if (!JWT_SECRET) {
  throw new Error('JWT_SECRET environment variable is required');
}

const KEY_BYTES = encoding.b64decode(JWT_SECRET, 'std');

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
  const pid = `00000000-0000-4000-8000-${padded}`;
  const token = signJwt(pid);

  const res = http.post(
    `${BASE_URL}/api/v1/events/${EVENT_PID}/registrations`,
    JSON.stringify({ reason: `Load test application from user ${__VU}: verifying non-blocking pending queue.` }),
    {
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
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
