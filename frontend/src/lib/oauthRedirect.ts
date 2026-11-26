const GOOGLE_OAUTH_HOSTS = new Set(['accounts.google.com']);

function isLoopbackHost(hostname: string): boolean {
  return hostname === '127.0.0.1' || hostname === 'localhost';
}

export function isSafeOAuthAuthorizeUrl(rawUrl: string): boolean {
  const trimmed = rawUrl.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed, window.location.origin);
    const localContext =
      import.meta.env.DEV ||
      (window.location.protocol === 'http:' && isLoopbackHost(window.location.hostname));
    if (parsed.protocol === 'https:') {
      return (
        parsed.origin === window.location.origin ||
        GOOGLE_OAUTH_HOSTS.has(parsed.hostname) ||
        (localContext && isLoopbackHost(parsed.hostname))
      );
    }
    if (parsed.protocol === 'http:' && localContext) {
      return parsed.origin === window.location.origin || isLoopbackHost(parsed.hostname);
    }
    return false;
  } catch {
    return false;
  }
}

export function redirectToOAuthAuthorizeUrl(authorizeUrl: string): void {
  if (!isSafeOAuthAuthorizeUrl(authorizeUrl)) {
    throw new Error('Refusing unsafe OAuth redirect URL.');
  }
  window.location.assign(authorizeUrl);
}
