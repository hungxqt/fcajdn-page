/**
 * Layout of the downloadable ticket image (PNG drawn on a canvas). The title wraps, so every element
 * below it moves down by one line height per extra title line, and the canvas grows to fit.
 */

export const TICKET_IMAGE_WIDTH = 720;
/** Minimum height; a ticket with a short title keeps the original 720×960 image. */
export const TICKET_IMAGE_MIN_HEIGHT = 960;
export const TICKET_IMAGE_PADDING_X = 64;
export const TICKET_IMAGE_TITLE_TOP = 78;
export const TICKET_IMAGE_TITLE_LINE_HEIGHT = 44;
export const TICKET_IMAGE_TITLE_MAX_WIDTH = TICKET_IMAGE_WIDTH - 2 * TICKET_IMAGE_PADDING_X;
export const TICKET_IMAGE_QR_SIZE = 408;
/** Space kept under the last baseline so descenders and diacritics are not cut. */
export const TICKET_IMAGE_BOTTOM_PADDING = 48;

export interface TicketImageLayout {
  width: number;
  height: number;
  /** Baseline of each title line. */
  titleBaselines: number[];
  nameBaseline: number;
  dateBaseline: number;
  qrTop: number;
  qrLeft: number;
  qrSize: number;
  codeBaseline: number;
  footerBaseline: number;
}

/** Splits `text` into lines no wider than `maxWidth` (a single word longer than that keeps its own line). */
export function wrapTicketTitle(text: string, maxWidth: number, measure: (value: string) => number): string[] {
  const words = text.trim().split(/\s+/).filter(Boolean);
  const lines: string[] = [];
  let line = '';
  for (const word of words) {
    const candidate = line ? `${line} ${word}` : word;
    if (line && measure(candidate) > maxWidth) {
      lines.push(line);
      line = word;
    } else {
      line = candidate;
    }
  }
  if (line) lines.push(line);
  return lines.length > 0 ? lines : [''];
}

export function ticketImageLayout(titleLineCount: number): TicketImageLayout {
  const lines = Math.max(1, Math.floor(titleLineCount));
  const titleBaselines = Array.from(
    { length: lines },
    (_, index) => TICKET_IMAGE_TITLE_TOP + index * TICKET_IMAGE_TITLE_LINE_HEIGHT,
  );
  const titleBottom = titleBaselines[lines - 1];
  const footerBaseline = titleBottom + 650;
  return {
    width: TICKET_IMAGE_WIDTH,
    height: Math.max(TICKET_IMAGE_MIN_HEIGHT, footerBaseline + TICKET_IMAGE_BOTTOM_PADDING),
    titleBaselines,
    nameBaseline: titleBottom + 54,
    dateBaseline: titleBottom + 94,
    qrTop: titleBottom + 140,
    qrLeft: (TICKET_IMAGE_WIDTH - TICKET_IMAGE_QR_SIZE) / 2,
    qrSize: TICKET_IMAGE_QR_SIZE,
    codeBaseline: titleBottom + 604,
    footerBaseline,
  };
}
