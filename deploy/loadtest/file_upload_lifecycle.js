import http from 'k6/http';
import crypto from 'k6/crypto';
import encoding from 'k6/encoding';
import { check } from 'k6';
import { Counter, Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'https://127.0.0.1';
const JWT_SECRET = __ENV.JWT_SECRET;
const OTHER_USER_PID = '00000000-0000-4000-8000-000000000001';

if (!JWT_SECRET) {
  throw new Error('JWT_SECRET environment variable is required');
}

const KEY_BYTES = encoding.b64decode(JWT_SECRET, 'std');

const status500 = new Counter('status_500');
const completeStatus400 = new Counter('complete_status_400');
const completeStatus409 = new Counter('complete_status_409');
const completeStatus503 = new Counter('complete_status_503');
const storageCompleteMs = new Trend('storage_complete_duration_ms', true);

export const options = {
  insecureSkipTLSVerify: true,
  scenarios: {
    upload_lifecycle_10: {
      executor: 'per-vu-iterations',
      vus: 10,
      iterations: 1,
      maxDuration: '30s',
    },
  },
  thresholds: {
    checks: ['rate==1'],
    status_500: ['count==0'],
    // Keep strict <500ms p95 on local API paths (validation, BOLA, presign init, rate limit);
    // /complete makes an external storage stat() call (hits AWS S3 WAN in .env.prod.local).
    'http_req_duration{phase:local_api}': ['p(95)<500'],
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

function recordStatus(res, allow503) {
  if (res.status === 500 || (res.status > 500 && !(allow503 && res.status === 503))) {
    status500.add(1);
  }
}

function postInit(subPid, token, payload, expectedStatuses) {
  return http.post(
    `${BASE_URL}/api/v1/me/speaker-submissions/${subPid}/files`,
    JSON.stringify(payload),
    {
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
      },
      tags: { phase: 'local_api' },
      responseCallback: http.expectedStatuses(...expectedStatuses),
    }
  );
}

export default function () {
  const subPadded = ('000000000000' + __VU).slice(-12);
  const ownerPadded = ('000000000000' + (10 + __VU)).slice(-12);
  const subPid = `00000000-0000-4000-b400-${subPadded}`;
  const ownerPid = `00000000-0000-4000-8000-${ownerPadded}`;
  const ownerToken = signJwt(ownerPid);
  const otherToken = signJwt(OTHER_USER_PID);

  const validPayload = {
    filename: 'slides.pdf',
    content_type: 'application/pdf',
    size_bytes: 1048576,
  };

  // 1. Disallowed extension / MIME rejected (400 validation_failed; does not consume hourly quota)
  const badExtRes = postInit(
    subPid,
    ownerToken,
    {
      filename: 'slides.exe',
      content_type: 'application/octet-stream',
      size_bytes: 1024,
    },
    [400]
  );
  recordStatus(badExtRes, false);
  check(badExtRes, {
    'invalid ext/MIME returns 400 validation_failed': (r) =>
      r.status === 400 && r.json('error') === 'validation_failed',
  });

  // 2. Oversize file (> 25 MiB) rejected (400 validation_failed; does not consume hourly quota)
  const oversizeRes = postInit(
    subPid,
    ownerToken,
    {
      filename: 'slides.pdf',
      content_type: 'application/pdf',
      size_bytes: 50000000,
    },
    [400]
  );
  recordStatus(oversizeRes, false);
  check(oversizeRes, {
    'oversize file returns 400 validation_failed': (r) =>
      r.status === 400 && r.json('error') === 'validation_failed',
  });

  // 3. Anti-BOLA: another user cannot initialize upload on this submission (404 not_found)
  const bolaRes = postInit(subPid, otherToken, validPayload, [404]);
  recordStatus(bolaRes, false);
  check(bolaRes, {
    'BOLA upload init returns 404 not_found': (r) =>
      r.status === 404 && r.json('error') === 'not_found',
  });

  // 4. Valid upload init #1 (201 Created with InitUploadView: file + upload)
  const init1Res = postInit(subPid, ownerToken, validPayload, [201]);
  recordStatus(init1Res, false);
  let init1Body = null;
  try {
    init1Body = init1Res.json();
  } catch (_) {
    init1Body = null;
  }
  const fileId = init1Body && init1Body.file ? init1Body.file.id : null;
  check(init1Res, {
    'valid init #1 returns 201 with file.id and presigned upload target': (r) =>
      r.status === 201 &&
      Boolean(fileId) &&
      Boolean(init1Body && init1Body.upload && init1Body.upload.method === 'PUT') &&
      Boolean(init1Body && init1Body.upload && init1Body.upload.url) &&
      Boolean(init1Body && init1Body.upload && init1Body.upload.headers) &&
      Boolean(init1Body && init1Body.upload && init1Body.upload.expires_at),
  });

  // 5. Completing without uploading to object storage returns non-500 rejection (400/409/503)
  if (fileId) {
    const completeRes = http.post(
      `${BASE_URL}/api/v1/me/speaker-submissions/${subPid}/files/${fileId}/complete`,
      null,
      {
        headers: { Authorization: `Bearer ${ownerToken}` },
        tags: { phase: 'storage_complete' },
        responseCallback: http.expectedStatuses(400, 409, 503),
      }
    );
    recordStatus(completeRes, true);
    storageCompleteMs.add(completeRes.timings.duration);
    if (completeRes.status === 400) {
      completeStatus400.add(1);
    } else if (completeRes.status === 409) {
      completeStatus409.add(1);
    } else if (completeRes.status === 503) {
      completeStatus503.add(1);
    }
    check(completeRes, {
      'complete missing object rejected without 500 (400/409/503)': (r) => {
        if (r.status === 400) {
          return r.json('error') === 'validation_failed';
        }
        if (r.status === 503) {
          return r.json('error') === 'service_unavailable';
        }
        return r.status === 409;
      },
    });
  } else {
    check(init1Res, {
      'complete missing object rejected without 500 (400/409/503)': () => false,
    });
  }

  // 6. Remaining 4 valid upload inits up to max_upload_inits_per_hour = 5
  for (let i = 2; i <= 5; i += 1) {
    const res = postInit(
      subPid,
      ownerToken,
      {
        filename: `slides-v${i}.pdf`,
        content_type: 'application/pdf',
        size_bytes: 1048576,
      },
      [201]
    );
    recordStatus(res, false);
    let body = null;
    try {
      body = res.json();
    } catch (_) {
      body = null;
    }
    check(res, {
      [`valid init #${i} returns 201`]: (r) =>
        r.status === 201 && Boolean(body && body.file && body.file.id && body.upload && body.upload.url),
    });
  }

  // 7. 6th upload init within 1h triggers per-submission rate limit (409 upload_limit_reached)
  const rateLimitRes = postInit(subPid, ownerToken, validPayload, [409]);
  recordStatus(rateLimitRes, false);
  check(rateLimitRes, {
    '6th upload init returns 409 upload_limit_reached': (r) =>
      r.status === 409 && r.json('error') === 'upload_limit_reached',
  });
}
