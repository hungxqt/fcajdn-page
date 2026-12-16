export type ProfilePlatform = 'linkedin' | 'facebook';

const hosts = {
  linkedin: ['linkedin.com', 'www.linkedin.com', 'vn.linkedin.com', 'sg.linkedin.com', 'uk.linkedin.com'],
  facebook: ['facebook.com', 'www.facebook.com', 'm.facebook.com'],
};
const canonicalHosts = { linkedin: 'www.linkedin.com', facebook: 'www.facebook.com' };
const facebookRoutes = new Set([
  'about', 'ads', 'business', 'checkpoint', 'community', 'dialog', 'directory', 'events',
  'feed', 'friends', 'gaming', 'groups', 'help', 'home', 'login', 'logout', 'marketplace',
  'me', 'memories', 'messages', 'notifications', 'pages', 'people', 'permalink', 'photo',
  'photos', 'plugins', 'policies', 'privacy', 'profile', 'public', 'recover', 'reel', 'reels',
  'saved', 'search', 'settings', 'share', 'sharer', 'stories', 'story', 'terms', 'videos', 'watch',
]);

export const profileLinkErrors = {
  linkedin: 'Enter a personal LinkedIn URL such as https://www.linkedin.com/in/your-name.',
  facebook: 'Enter a personal Facebook URL such as https://www.facebook.com/your.name or a profile.php?id= link.',
};

type LinkResult =
  | { url: string; error?: never }
  | { url?: never; error: 'required' | 'invalid_url' | 'too_long' };

const invalid = { error: 'invalid_url' } as const;
const maxLength = 512;

function facebookUsername(name: string): boolean {
  const lower = name.toLowerCase();
  return /^[a-z\d]+(?:\.[a-z\d]+)*$/i.test(name) && !lower.endsWith('.php') && !facebookRoutes.has(lower);
}

export function normalizeProfileLink(platform: ProfilePlatform, input: string): LinkResult {
  if (/\p{Cc}/u.test(input)) return invalid;
  const value = input.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, '');
  if (!value) return { error: 'required' };
  if ([...value].length > maxLength) return { error: 'too_long' };
  if (/[\\\p{White_Space}]/u.test(value)) return invalid;

  // Preserve the raw authority and path so the parser cannot hide userinfo or dot segments.
  const parts = /^https:\/\/([^/?#]+)(\/[^?#]*)(?:\?([^#]*))?(?:#.*)?$/i.exec(value);
  if (!parts) return invalid;
  const [, authority, rawPath, query] = parts;
  if (!/^[a-z\d.]+(?::\d+)?$/i.test(authority)) return invalid;
  const hostname = authority.toLowerCase().replace(/:0*443$/, '');
  if (!hosts[platform].includes(hostname)) return invalid;
  try {
    if (new URL(value).hostname !== hostname) return invalid;
    const segments = rawPath.slice(1).replace(/\/$/, '').split('/').map(decodeURIComponent);
    const profilePhp = platform === 'facebook' && segments.length === 1 && segments[0] === 'profile.php';
    const validPath = platform === 'linkedin'
      ? segments.length === 2 && segments[0] === 'in' && /^[\p{L}\p{N}-]*[\p{L}\p{N}][\p{L}\p{N}-]*$/u.test(segments[1])
      : profilePhp || (segments.length === 1 && facebookUsername(segments[0]));
    if (!validPath) return invalid;

    let id: string | undefined;
    for (const parameter of query ? query.split('&') : []) {
      const split = parameter.indexOf('=');
      const key = decodeURIComponent(split < 0 ? parameter : parameter.slice(0, split));
      const data = decodeURIComponent(split < 0 ? '' : parameter.slice(split + 1));
      const tracking = key.toLowerCase();
      if (tracking.startsWith('utm_') || ['trk', 'fbclid', 'mibextid'].includes(tracking)) continue;
      if (!profilePhp || key !== 'id' || id !== undefined || !/^\d*[1-9]\d*$/.test(data)) return invalid;
      id = data;
    }
    if (profilePhp && id === undefined) return invalid;
    const path = segments.map(encodeURIComponent).join('/');
    const url = 'https://' + canonicalHosts[platform] + '/' + path + (id === undefined ? '' : '?id=' + id);
    return url.length > maxLength ? { error: 'too_long' } : { url };
  } catch {
    return invalid;
  }
}

export function profileLinkHref(platform: ProfilePlatform, value?: string | null): string | undefined {
  return value ? normalizeProfileLink(platform, value).url : undefined;
}

export function profileLinkForReview(
  platform: ProfilePlatform,
  value?: string | null,
  flagged?: boolean,
) {
  const result = normalizeProfileLink(platform, value ?? '');
  return { href: flagged ? undefined : result.url, invalid: Boolean(flagged || (result.error && result.error !== 'required')) };
}
