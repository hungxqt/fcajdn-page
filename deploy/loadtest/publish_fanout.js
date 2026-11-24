import http from 'k6/http';
import crypto from 'k6/crypto';
import { check, sleep } from 'k6';
import { Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const ORIGIN = __ENV.ORIGIN || BASE_URL;
const COOKIE_NAME = __ENV.SESSION_COOKIE_NAME || '__Host-eh_session';
const CSRF_SECRET = __ENV.CSRF_SECRET;
const EVENT_PID = '00000000-0000-4000-9000-000000000002';
const ADMIN_PID = '00000000-0000-4000-8200-000000000001';
const EXPECTED_RECIPIENTS = Number(__ENV.EXPECTED_RECIPIENTS || 60);

if (!CSRF_SECRET) {
  throw new Error('CSRF_SECRET environment variable is required');
}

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

function sessionHeaders(userPid, withCsrf) {
  const headers = { Cookie: `${COOKIE_NAME}=loadtest-session-${userPid}` };
  if (withCsrf) {
    const sessionPid = `00000000-0000-4000-a${userPid.slice(20)}`;
    const ts = Math.floor(Date.now() / 1000);
    const salt = 'loadtest0123456789';
    const sig = crypto.hmac('sha256', CSRF_SECRET, `a:${sessionPid}:${ts}:${salt}`, 'base64rawurl');
    headers.Origin = ORIGIN;
    headers['X-CSRF-Token'] = `a.${ts}.${salt}.${sig}`;
  }
  return headers;
}

export default function () {
  // The clock starts before the request, so publish latency is part of the measurement.
  const t0 = Date.now();
  const pubRes = http.post(
    `${BASE_URL}/api/v1/admin/events/${EVENT_PID}/publish`,
    null,
    { headers: sessionHeaders(ADMIN_PID, true) }
  );
  check(pubRes, { 'publish returned 200': (r) => r.status === 200 });

  let started = false;
  let completed = false;
  let lastBody = null;

  for (let i = 0; i < 150; i++) {
    const sumRes = http.get(
      `${BASE_URL}/api/v1/admin/events/${EVENT_PID}/notification-summary`,
      { headers: sessionHeaders(ADMIN_PID, false) }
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
