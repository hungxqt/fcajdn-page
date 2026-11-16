import http from 'k6/http';
import crypto from 'k6/crypto';
import encoding from 'k6/encoding';
import { check } from 'k6';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const JWT_SECRET = __ENV.JWT_SECRET || '';
const ADMIN_PID = '00000000-0000-4000-8200-000000000001';
const APPROVAL_EVENT_PID = '00000000-0000-4000-9000-000000000005';
const EVENT_COUNT = 20;

const KEY_BYTES = JWT_SECRET ? encoding.b64decode(JWT_SECRET, 'std') : null;

export const options = {
  insecureSkipTLSVerify: true,
  vus: Number(__ENV.VUS || 20),
  duration: __ENV.DURATION || '60s',
  thresholds: {
    checks: ['rate==1'],
    http_req_failed: ['rate==0'],
    http_req_duration: ['p(95)<300', 'p(99)<500'],
  },
};

function padded(n) {
  return ('000000000000' + n).slice(-12);
}

function adminToken() {
  const header = encoding.b64encode(JSON.stringify({ typ: 'JWT', alg: 'HS512' }), 'rawurl');
  const exp = Math.floor(Date.now() / 1000) + 3600;
  const payload = encoding.b64encode(JSON.stringify({ pid: ADMIN_PID, exp: exp, tv: 0 }), 'rawurl');
  const signingInput = `${header}.${payload}`;
  const sig = crypto.hmac('sha512', KEY_BYTES, signingInput, 'base64rawurl');
  return `${signingInput}.${sig}`;
}

export default function () {
  const r = Math.random();
  if (r < 0.35) {
    const res = http.get(`${BASE_URL}/api/v1/events?page=1&page_size=20`, {
      tags: { endpoint: 'events_list' },
    });
    check(res, { 'events list 200': (x) => x.status === 200 });
  } else if (r < 0.65) {
    const idx = Math.floor(Math.random() * EVENT_COUNT) + 1;
    const pid = `00000000-0000-4000-9100-${padded(idx)}`;
    const res = http.get(`${BASE_URL}/api/v1/events/${pid}`, {
      tags: { endpoint: 'events_detail' },
    });
    check(res, { 'event detail 200': (x) => x.status === 200 });
  } else if (r < 0.85 || !KEY_BYTES) {
    const idx = Math.floor(Math.random() * EVENT_COUNT) + 1;
    const pid = `00000000-0000-4000-9100-${padded(idx)}`;
    const res = http.get(`${BASE_URL}/api/v1/events/${pid}/program`, {
      tags: { endpoint: 'event_program' },
    });
    check(res, { 'event program 200': (x) => x.status === 200 });
  } else if (r < 0.93) {
    // V57: admin event list with indexed pending_application_count aggregation
    const res = http.get(`${BASE_URL}/api/v1/admin/events?page=1&page_size=25`, {
      headers: { Authorization: `Bearer ${adminToken()}` },
      tags: { endpoint: 'admin_events_list' },
    });
    check(res, { 'admin events list 200': (x) => x.status === 200 });
  } else {
    // V57: admin pending queue (API-52) & event attendees pending summary (API-36)
    const headers = { Authorization: `Bearer ${adminToken()}` };
    const queueRes = http.get(
      `${BASE_URL}/api/v1/admin/registrations?status=pending&page=1&page_size=25`,
      { headers, tags: { endpoint: 'admin_registrations_queue' } }
    );
    const attRes = http.get(
      `${BASE_URL}/api/v1/admin/events/${APPROVAL_EVENT_PID}/registrations?status=pending&page=1&page_size=25`,
      { headers, tags: { endpoint: 'admin_event_registrations_pending' } }
    );
    check(queueRes, { 'admin registrations queue 200': (x) => x.status === 200 });
    check(attRes, { 'admin event registrations 200': (x) => x.status === 200 });
  }
}
