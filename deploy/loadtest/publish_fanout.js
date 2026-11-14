import http from 'k6/http';
import crypto from 'k6/crypto';
import encoding from 'k6/encoding';
import { check, sleep } from 'k6';
import { Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const JWT_SECRET = __ENV.JWT_SECRET;
const EVENT_PID = '00000000-0000-4000-9000-000000000002';
const SPEAKER_PID = '00000000-0000-4000-8100-000000000001';
const ADMIN_PID = '00000000-0000-4000-8200-000000000001';
const EXPECTED_RECIPIENTS = Number(__ENV.EXPECTED_RECIPIENTS || 60);

if (!JWT_SECRET) {
  throw new Error('JWT_SECRET environment variable is required');
}

const KEY_BYTES = encoding.b64decode(JWT_SECRET, 'std');

const fanoutStartMs = new Trend('fanout_start_ms', true);
const fanoutCreatedMs = new Trend('fanout_created_ms', true);

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    publish_once: {
      executor: 'shared-iterations',
      vus: 1,
      iterations: 1,
      maxDuration: '30s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    http_req_failed: ['rate==0'],
    fanout_start_ms: ['p(95)<5000'],
    fanout_created_ms: ['p(95)<5000'],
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
  const speakerToken = signJwt(SPEAKER_PID);
  const adminToken = signJwt(ADMIN_PID);

  // The clock starts before the request, so publish latency is part of the measurement.
  const t0 = Date.now();
  const pubRes = http.post(
    `${BASE_URL}/api/v1/events/${EVENT_PID}/publish`,
    null,
    { headers: { Authorization: `Bearer ${speakerToken}` } }
  );
  check(pubRes, { 'publish returned 200': (r) => r.status === 200 });

  let started = false;
  let completed = false;
  let lastBody = null;

  for (let i = 0; i < 150; i++) {
    const sumRes = http.get(
      `${BASE_URL}/api/v1/admin/events/${EVENT_PID}/notification-summary`,
      { headers: { Authorization: `Bearer ${adminToken}` } }
    );
    if (sumRes.status === 200) {
      lastBody = JSON.parse(sumRes.body);
      if (!started && (lastBody.outbox_status === 'processing' || lastBody.outbox_status === 'processed')) {
        fanoutStartMs.add(Date.now() - t0);
        started = true;
      }
      if (lastBody.outbox_status === 'processed' && lastBody.recipients_created >= EXPECTED_RECIPIENTS) {
        fanoutCreatedMs.add(Date.now() - t0);
        completed = true;
        break;
      }
    }
    sleep(0.1);
  }

  check(lastBody, {
    'fanout started': () => started,
    'outbox processed with >=60 recipients': (b) =>
      completed && b && b.outbox_status === 'processed' && b.recipients_created >= EXPECTED_RECIPIENTS,
  });
}
