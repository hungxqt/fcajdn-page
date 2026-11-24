export interface PasskeyCapabilities {
  supported: boolean;
  conditionalGet: boolean;
  platformAuthenticator: boolean;
}

type SignalUnknownCredentialInput = { rpId: string; credentialId: string };
type SignalAllAcceptedInput = { rpId: string; userId: string; allAcceptedCredentialIds: string[] };
type SignalUserDetailsInput = { rpId: string; userId: string; name: string; displayName: string };

type ExtendedPublicKeyCredentialStatic = typeof PublicKeyCredential & {
  getClientCapabilities?: () => Promise<Record<string, boolean>>;
  parseCreationOptionsFromJSON?: (options: Record<string, unknown>) => PublicKeyCredentialCreationOptions;
  parseRequestOptionsFromJSON?: (options: Record<string, unknown>) => PublicKeyCredentialRequestOptions;
  signalUnknownCredential?: (opts: SignalUnknownCredentialInput) => Promise<void>;
  signalAllAcceptedCredentials?: (opts: SignalAllAcceptedInput) => Promise<void>;
  signalCurrentUserDetails?: (opts: SignalUserDetailsInput) => Promise<void>;
};

export function isValidBase64Url(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    value.length % 4 !== 1 &&
    /^[A-Za-z0-9_-]+$/.test(value)
  );
}

export function base64UrlToUint8Array(value: string): Uint8Array {
  const padded = value.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (value.length % 4)) % 4);
  const bin = atob(padded);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

export function uint8ArrayToBase64Url(buffer: ArrayBuffer | ArrayBufferView): string {
  const bytes = buffer instanceof Uint8Array
    ? buffer
    : ArrayBuffer.isView(buffer)
      ? new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength)
      : new Uint8Array(buffer);
  let bin = '';
  for (let i = 0; i < bytes.length; i += 1) {
    bin += String.fromCharCode(bytes[i]);
  }
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export async function getPasskeyCapabilities(): Promise<PasskeyCapabilities> {
  if (typeof window === 'undefined' || typeof window.PublicKeyCredential === 'undefined') {
    return { supported: false, conditionalGet: false, platformAuthenticator: false };
  }
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.getClientCapabilities === 'function') {
    try {
      const caps = await pkc.getClientCapabilities();
      return {
        supported: true,
        conditionalGet: Boolean(caps.conditionalGet),
        platformAuthenticator: Boolean(
          caps.passkeyPlatformAuthenticator ?? caps.userVerifyingPlatformAuthenticator,
        ),
      };
    } catch {
      // Fallback to legacy static capability methods below.
    }
  }
  const [conditionalGet, platformAuthenticator] = await Promise.all([
    typeof pkc.isConditionalMediationAvailable === 'function'
      ? pkc.isConditionalMediationAvailable().catch(() => false)
      : Promise.resolve(false),
    typeof pkc.isUserVerifyingPlatformAuthenticatorAvailable === 'function'
      ? pkc.isUserVerifyingPlatformAuthenticatorAvailable().catch(() => false)
      : Promise.resolve(false),
  ]);
  return { supported: true, conditionalGet, platformAuthenticator };
}

export function parseCreationOptions(raw: Record<string, unknown>): PublicKeyCredentialCreationOptions {
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.parseCreationOptionsFromJSON === 'function') {
    return pkc.parseCreationOptionsFromJSON(raw);
  }
  const obj = { ...raw } as Record<string, unknown>;
  const userObj = (obj.user as Record<string, unknown> | undefined) ?? {};
  const excludeList = Array.isArray(obj.excludeCredentials)
    ? (obj.excludeCredentials as Array<Record<string, unknown>>)
    : [];
  return {
    ...(obj as unknown as PublicKeyCredentialCreationOptions),
    challenge: base64UrlToUint8Array(String(obj.challenge ?? '')).buffer as ArrayBuffer,
    user: {
      ...(userObj as unknown as PublicKeyCredentialUserEntity),
      id: base64UrlToUint8Array(String(userObj.id ?? '')).buffer as ArrayBuffer,
    },
    excludeCredentials: excludeList.map((cred) => ({
      type: 'public-key' as const,
      id: base64UrlToUint8Array(String(cred.id ?? '')).buffer as ArrayBuffer,
      transports: Array.isArray(cred.transports) ? (cred.transports as AuthenticatorTransport[]) : undefined,
    })),
  };
}

export function parseRequestOptions(raw: Record<string, unknown>): PublicKeyCredentialRequestOptions {
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.parseRequestOptionsFromJSON === 'function') {
    return pkc.parseRequestOptionsFromJSON(raw);
  }
  const obj = { ...raw } as Record<string, unknown>;
  const allowList = Array.isArray(obj.allowCredentials)
    ? (obj.allowCredentials as Array<Record<string, unknown>>)
    : [];
  return {
    ...(obj as unknown as PublicKeyCredentialRequestOptions),
    challenge: base64UrlToUint8Array(String(obj.challenge ?? '')).buffer as ArrayBuffer,
    allowCredentials: allowList.map((cred) => ({
      type: 'public-key' as const,
      id: base64UrlToUint8Array(String(cred.id ?? '')).buffer as ArrayBuffer,
      transports: Array.isArray(cred.transports) ? (cred.transports as AuthenticatorTransport[]) : undefined,
    })),
  };
}

export function serializeCredentialToJSON(credential: PublicKeyCredential): Record<string, unknown> {
  const withToJson = credential as PublicKeyCredential & { toJSON?: () => Record<string, unknown> };
  if (typeof withToJson.toJSON === 'function') {
    return withToJson.toJSON();
  }
  const res = credential.response as AuthenticatorAttestationResponse & AuthenticatorAssertionResponse & {
    getTransports?: () => string[];
  };
  if ('attestationObject' in credential.response) {
    return {
      id: credential.id,
      rawId: uint8ArrayToBase64Url(credential.rawId),
      type: credential.type,
      authenticatorAttachment: credential.authenticatorAttachment ?? undefined,
      response: {
        clientDataJSON: uint8ArrayToBase64Url(res.clientDataJSON),
        attestationObject: uint8ArrayToBase64Url(res.attestationObject),
        transports: typeof res.getTransports === 'function' ? res.getTransports() : undefined,
      },
      clientExtensionResults: credential.getClientExtensionResults(),
    };
  }
  const assertRes = credential.response as AuthenticatorAssertionResponse;
  return {
    id: credential.id,
    rawId: uint8ArrayToBase64Url(credential.rawId),
    type: credential.type,
    authenticatorAttachment: credential.authenticatorAttachment ?? undefined,
    response: {
      clientDataJSON: uint8ArrayToBase64Url(assertRes.clientDataJSON),
      authenticatorData: uint8ArrayToBase64Url(assertRes.authenticatorData),
      signature: uint8ArrayToBase64Url(assertRes.signature),
      userHandle: assertRes.userHandle ? uint8ArrayToBase64Url(assertRes.userHandle) : null,
    },
    clientExtensionResults: credential.getClientExtensionResults(),
  };
}

export async function safeSignalUnknownCredential(
  rpId: string | undefined,
  credentialId: string | undefined,
): Promise<void> {
  if (typeof window === 'undefined' || typeof window.PublicKeyCredential === 'undefined') return;
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.signalUnknownCredential !== 'function') return;
  if (!rpId || !isValidBase64Url(credentialId)) {
    console.warn('WebAuthn Signal skipped: server rpId and valid unpadded Base64URL credentialId required.');
    return;
  }
  try {
    await pkc.signalUnknownCredential({ rpId, credentialId });
  } catch (err) {
    console.warn('signalUnknownCredential warning:', err);
  }
}

export async function safeSignalAllAcceptedCredentials(
  rpId: string | undefined,
  userId: string | undefined,
  credentialIds: string[],
): Promise<void> {
  if (typeof window === 'undefined' || typeof window.PublicKeyCredential === 'undefined') return;
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.signalAllAcceptedCredentials !== 'function') return;
  if (!rpId || !isValidBase64Url(userId) || !credentialIds.every(isValidBase64Url)) {
    console.warn('SignalAllAcceptedCredentials skipped: valid server rpId, userId, and credential IDs required.');
    return;
  }
  try {
    await pkc.signalAllAcceptedCredentials({
      rpId,
      userId,
      allAcceptedCredentialIds: credentialIds,
    });
  } catch (err) {
    console.warn('signalAllAcceptedCredentials warning:', err);
  }
}

export async function safeSignalCurrentUserDetails(
  rpId: string | undefined,
  userId: string | undefined,
  name: string,
  displayName: string,
): Promise<void> {
  if (typeof window === 'undefined' || typeof window.PublicKeyCredential === 'undefined') return;
  const pkc = window.PublicKeyCredential as ExtendedPublicKeyCredentialStatic;
  if (typeof pkc.signalCurrentUserDetails !== 'function') return;
  if (!rpId || !isValidBase64Url(userId)) {
    console.warn('SignalCurrentUserDetails skipped: valid server rpId and userId required.');
    return;
  }
  try {
    await pkc.signalCurrentUserDetails({ rpId, userId, name, displayName });
  } catch (err) {
    console.warn('signalCurrentUserDetails warning:', err);
  }
}
