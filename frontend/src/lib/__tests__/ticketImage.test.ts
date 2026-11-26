import { describe, expect, it } from 'vitest';
import {
  TICKET_IMAGE_MIN_HEIGHT,
  TICKET_IMAGE_TITLE_LINE_HEIGHT,
  ticketImageLayout,
  wrapTicketTitle,
} from '../ticketImage';

describe('ticket image layout (BUG-07)', () => {
  it('keeps the original 720×960 image for a one-line title', () => {
    const layout = ticketImageLayout(1);
    expect(layout.width).toBe(720);
    expect(layout.height).toBe(TICKET_IMAGE_MIN_HEIGHT);
    expect(layout.codeBaseline).toBe(682);
    expect(layout.qrTop + layout.qrSize).toBe(626);
  });

  it.each([7, 8, 9])('fits the QR, the ticket code and the footer for a %i-line title', (lines) => {
    const layout = ticketImageLayout(lines);
    const shift = (lines - 1) * TICKET_IMAGE_TITLE_LINE_HEIGHT;
    // Same positions as before the fix: only the canvas height changes.
    expect(layout.codeBaseline).toBe(682 + shift);
    expect(layout.qrTop + layout.qrSize).toBe(626 + shift);
    expect(layout.titleBaselines).toHaveLength(lines);
    // Everything ends inside the canvas, with room under the last baseline for descenders and diacritics.
    expect(layout.qrTop + layout.qrSize).toBeLessThan(layout.height);
    expect(layout.codeBaseline).toBeLessThan(layout.footerBaseline);
    expect(layout.height - layout.footerBaseline).toBeGreaterThanOrEqual(40);
  });

  it('grows the image with the number of title lines', () => {
    const heights = [7, 8, 9].map((lines) => ticketImageLayout(lines).height);
    expect(heights[1] - heights[0]).toBe(TICKET_IMAGE_TITLE_LINE_HEIGHT);
    expect(heights[2] - heights[1]).toBe(TICKET_IMAGE_TITLE_LINE_HEIGHT);
    expect(heights[0]).toBeGreaterThan(TICKET_IMAGE_MIN_HEIGHT);
  });

  it('wraps a title to lines no wider than the limit, as the canvas draws it', () => {
    const measure = (value: string) => value.length * 10;
    const lines = wrapTicketTitle('aaaa bbbb cccc dddd eeee', 90, measure);
    expect(lines).toEqual(['aaaa bbbb', 'cccc dddd', 'eeee']);
    expect(wrapTicketTitle('', 90, measure)).toEqual(['']);
    // A long word keeps its own line instead of looping.
    expect(wrapTicketTitle('short averyveryverylongword end', 90, measure)).toEqual(['short', 'averyveryverylongword', 'end']);
  });

  it('a 9-line title wrapped by the measurer gets a canvas that holds the QR', () => {
    const measure = (value: string) => value.length * 10;
    const title = Array.from({ length: 9 }, (_, index) => `line${index}xxxxx`).join(' ');
    const lines = wrapTicketTitle(title, 100, measure);
    expect(lines).toHaveLength(9);
    const layout = ticketImageLayout(lines.length);
    expect(layout.qrTop + layout.qrSize).toBeLessThan(layout.height);
    expect(layout.footerBaseline).toBeLessThan(layout.height);
  });
});
