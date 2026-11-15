import http from 'k6/http';
import { check } from 'k6';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const EVENT_COUNT = 20;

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

export default function () {
  const r = Math.random();
  if (r < 0.4) {
    const res = http.get(`${BASE_URL}/api/v1/events?page=1&page_size=20`, {
      tags: { endpoint: 'events_list' },
    });
    check(res, { 'events list 200': (x) => x.status === 200 });
  } else if (r < 0.8) {
    const idx = Math.floor(Math.random() * EVENT_COUNT) + 1;
    const pid = `00000000-0000-4000-9100-${padded(idx)}`;
    const res = http.get(`${BASE_URL}/api/v1/events/${pid}`, {
      tags: { endpoint: 'events_detail' },
    });
    check(res, { 'event detail 200': (x) => x.status === 200 });
  } else {
    const idx = Math.floor(Math.random() * EVENT_COUNT) + 1;
    const pid = `00000000-0000-4000-9100-${padded(idx)}`;
    const res = http.get(`${BASE_URL}/api/v1/events/${pid}/program`, {
      tags: { endpoint: 'event_program' },
    });
    check(res, { 'event program 200': (x) => x.status === 200 });
  }
}
