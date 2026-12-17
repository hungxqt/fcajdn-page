import { expect, it } from 'vitest';
import examples from './profileLinks.fixtures.json';
import { normalizeProfileLink, type ProfilePlatform } from '../profileLinks';

it.each(examples)('validates $platform profile link $input', ({ platform, input, expected }) => {
  const result = normalizeProfileLink(platform as ProfilePlatform, input);
  expect(result.url ?? result.error).toBe(expected);
  if (result.url) expect(normalizeProfileLink(platform as ProfilePlatform, result.url)).toEqual(result);
});
