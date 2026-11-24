import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api';
import { getFriendlyErrorMessage } from '../errors';
import { analyzePcmBuffer } from '../wasmAudio';
import {
  base64UrlToUint8Array,
  getPasskeyCapabilities,
  isValidBase64Url,
  parseCreationOptions,
  parseRequestOptions,
  safeSignalAllAcceptedCredentials,
  safeSignalCurrentUserDetails,
  safeSignalUnknownCredential,
  uint8ArrayToBase64Url,
} from '../webauthn';

describe('Wave 5 utilities: rehearsal DSP, WebAuthn helpers & Signal gating, errors', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  describe('analyzePcmBuffer (upload-only rehearsal audio diagnostics)', () => {
    it('flags an empty PCM buffer as quiet with 0 duration', () => {
      const result = analyzePcmBuffer(new Float32Array(0), 48_000, false);
      expect(result.verdict).toBe('quiet');
      expect(result.durationSeconds).toBe(0);
      expect(result.clippedSamples).toBe(0);
      expect(result.usedWorklet).toBe(false);
    });

    it('detects balanced speech levels as optimal with zero clipping', () => {
      const sampleRate = 16_000;
      const samples = new Float32Array(sampleRate);
      for (let i = 0; i < samples.length; i += 1) {
        samples[i] = 0.25 * Math.sin((2 * Math.PI * 220 * i) / sampleRate);
      }
      const result = analyzePcmBuffer(samples, sampleRate, true);
      expect(result.verdict).toBe('optimal');
      expect(result.clippedSamples).toBe(0);
      expect(result.durationSeconds).toBe(1);
      expect(result.rmsDb).toBeGreaterThan(-24);
      expect(result.rmsDb).toBeLessThan(-10);
      expect(result.usedWorklet).toBe(true);
    });

    it('flags samples >= 0.99 amplitude as hot with clipping count', () => {
      const samples = new Float32Array([0.5, 0.995, -0.999, 0.4, 0.1]);
      const result = analyzePcmBuffer(samples, 44_100);
      expect(result.verdict).toBe('hot');
      expect(result.clippedSamples).toBe(2);
    });

    it('flags very quiet buffers as quiet', () => {
      const samples = new Float32Array(1000).fill(0.0005);
      const result = analyzePcmBuffer(samples, 44_100);
      expect(result.verdict).toBe('quiet');
      expect(result.silenceRatio).toBe(1);
    });
  });

  describe('WebAuthn helpers & Signal API validation', () => {
    it('validates unpadded Base64URL identifiers strictly and round-trips bytes', () => {
      expect(isValidBase64Url('AQID')).toBe(true);
      expect(isValidBase64Url('abc-def_123')).toBe(true);
      expect(isValidBase64Url('')).toBe(false);
      expect(isValidBase64Url('AQ==')).toBe(false);
      expect(isValidBase64Url('a+b/c')).toBe(false);
      expect(isValidBase64Url('a')).toBe(false);

      const raw = new Uint8Array([0, 255, 62, 63, 42, 128]);
      const encoded = uint8ArrayToBase64Url(raw);
      expect(isValidBase64Url(encoded)).toBe(true);
      expect(Array.from(base64UrlToUint8Array(encoded))).toEqual(Array.from(raw));
    });

    it('detects unsupported passkeys cleanly when PublicKeyCredential is absent', async () => {
      const descriptor = Object.getOwnPropertyDescriptor(window, 'PublicKeyCredential');
      Object.defineProperty(window, 'PublicKeyCredential', {
        configurable: true,
        value: undefined,
      });
      try {
        const caps = await getPasskeyCapabilities();
        expect(caps).toEqual({
          supported: false,
          conditionalGet: false,
          platformAuthenticator: false,
        });
      } finally {
        if (descriptor) {
          Object.defineProperty(window, 'PublicKeyCredential', descriptor);
        }
      }
    });

    it('decodes challenge and credential IDs in fallback parseRequestOptions and parseCreationOptions', () => {
      const descriptor = Object.getOwnPropertyDescriptor(window, 'PublicKeyCredential');
      Object.defineProperty(window, 'PublicKeyCredential', {
        configurable: true,
        value: {},
      });
      try {
        const reqOpts = parseRequestOptions({
          challenge: 'AQID',
          allowCredentials: [{ id: 'BAUG', type: 'public-key', transports: ['internal'] }],
        });
        expect(Array.from(new Uint8Array(reqOpts.challenge as ArrayBuffer))).toEqual([1, 2, 3]);
        expect(Array.from(new Uint8Array(reqOpts.allowCredentials?.[0]?.id as ArrayBuffer))).toEqual([4, 5, 6]);

        const createOpts = parseCreationOptions({
          challenge: 'AQID',
          user: { id: 'BwgJ', name: 'a@b.c', displayName: 'Alice' },
          excludeCredentials: [{ id: 'CgsM', type: 'public-key' }],
        });
        expect(Array.from(new Uint8Array(createOpts.challenge as ArrayBuffer))).toEqual([1, 2, 3]);
        expect(Array.from(new Uint8Array(createOpts.user.id as ArrayBuffer))).toEqual([7, 8, 9]);
        expect(Array.from(new Uint8Array(createOpts.excludeCredentials?.[0]?.id as ArrayBuffer))).toEqual([10, 11, 12]);
      } finally {
        if (descriptor) {
          Object.defineProperty(window, 'PublicKeyCredential', descriptor);
        }
      }
    });

    it('skips Signal API calls without server rpId or valid Base64URL IDs and invokes when valid', async () => {
      const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
      const signalUnknownCredential = vi.fn().mockResolvedValue(undefined);
      const signalAllAcceptedCredentials = vi.fn().mockResolvedValue(undefined);
      const signalCurrentUserDetails = vi.fn().mockResolvedValue(undefined);
      const descriptor = Object.getOwnPropertyDescriptor(window, 'PublicKeyCredential');
      Object.defineProperty(window, 'PublicKeyCredential', {
        configurable: true,
        value: {
          signalUnknownCredential,
          signalAllAcceptedCredentials,
          signalCurrentUserDetails,
        },
      });
      try {
        await safeSignalUnknownCredential('', 'AQID');
        await safeSignalUnknownCredential('example.com', 'not-valid=');
        await safeSignalAllAcceptedCredentials('example.com', 'AQID', ['bad+char']);
        await safeSignalCurrentUserDetails('', 'AQID', 'a@b.c', 'Alice');
        expect(signalUnknownCredential).not.toHaveBeenCalled();
        expect(signalAllAcceptedCredentials).not.toHaveBeenCalled();
        expect(signalCurrentUserDetails).not.toHaveBeenCalled();
        expect(warnSpy).toHaveBeenCalledTimes(4);

        await safeSignalUnknownCredential('example.com', 'AQID');
        await safeSignalAllAcceptedCredentials('example.com', 'BwgJ', ['AQID', 'BAUG']);
        await safeSignalCurrentUserDetails('example.com', 'BwgJ', 'a@b.c', 'Alice');
        expect(signalUnknownCredential).toHaveBeenCalledWith({
          rpId: 'example.com',
          credentialId: 'AQID',
        });
        expect(signalAllAcceptedCredentials).toHaveBeenCalledWith({
          rpId: 'example.com',
          userId: 'BwgJ',
          allAcceptedCredentialIds: ['AQID', 'BAUG'],
        });
        expect(signalCurrentUserDetails).toHaveBeenCalledWith({
          rpId: 'example.com',
          userId: 'BwgJ',
          name: 'a@b.c',
          displayName: 'Alice',
        });
      } finally {
        if (descriptor) {
          Object.defineProperty(window, 'PublicKeyCredential', descriptor);
        }
      }
    });
  });

  describe('Wave 5 error mappings', () => {
    it('maps Wave 5 error codes to clear English messages', () => {
      const cases: Array<[string, RegExp]> = [
        ['qa_disabled', /Q&A is currently disabled/i],
        ['qa_check_in_required', /Check in at the event/i],
        ['question_limit_reached', /maximum number of questions/i],
        ['series_slug_already_exists', /already uses that URL slug/i],
        ['co_speaker_already_invited', /already been invited/i],
        ['passkey_not_found', /passkey could not be found/i],
        ['session_cannot_renew', /maximum lifetime/i],
        ['cannot_revoke_current_session', /Use Sign out/i],
      ];
      for (const [code, pattern] of cases) {
        expect(
          getFriendlyErrorMessage(
            new ApiError({ status: 400, code, description: 'fallback' }),
          ),
        ).toMatch(pattern);
      }
    });
  });
});
