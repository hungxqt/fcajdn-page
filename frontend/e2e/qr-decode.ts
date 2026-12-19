import jsQR from 'jsqr';
import { PNG } from 'pngjs';

/**
 * Decodes the first QR code in a PNG (a Playwright screenshot or a downloaded image), or returns
 * null when none is readable. Only dark-on-light codes are accepted, as a phone camera or the
 * check-in scanner would read them.
 */
export function decodeQrPng(buf: Buffer): string | null {
  const png = PNG.sync.read(buf);
  const result = jsQR(new Uint8ClampedArray(png.data.buffer, png.data.byteOffset, png.data.length), png.width, png.height, {
    inversionAttempts: 'dontInvert',
  });
  return result?.data ?? null;
}
