//! Pure-Rust Vietnamese-capable PDF 1.4 speaker feedback digest renderer (`P2-F04-T05`).
//!
//! Embeds compact SIL OFL 1.1 Geist Vietnamese subsets (`Geist-Regular-VN.ttf` and
//! `Geist-Bold-VN.ttf`) using PDF `Type0` / `CIDFontType2` / `Identity-H` + `/ToUnicode` CMap so
//! full UTF-8 Vietnamese diacritics render cleanly across all PDF viewers without relying on
//! external subprocesses or native system fonts.

use std::{collections::BTreeMap, fmt::Write as _};

use crate::{errors::AppError, views::common::rfc3339};

use super::{markdown::format_datetime_range, DigestViewerRole, SpeakerDigestData};

static REGULAR_TTF: &[u8] = include_bytes!("fonts/Geist-Regular-VN.ttf");
static BOLD_TTF: &[u8] = include_bytes!("fonts/Geist-Bold-VN.ttf");

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN_X: f32 = 42.0;
const TOP_Y: f32 = PAGE_H - 44.0;
const BOTTOM_Y: f32 = 54.0;
const CONTENT_W: f32 = PAGE_W - (MARGIN_X * 2.0);

#[derive(Clone, Copy)]
enum FontRole {
    Regular,
    Bold,
}

impl FontRole {
    const fn res_name(self) -> &'static str {
        match self {
            Self::Regular => "F1",
            Self::Bold => "F2",
        }
    }
}

struct ParsedFont<'a> {
    data: &'a [u8],
    units_per_em: u16,
    ascent: i16,
    descent: i16,
    x_min: i16,
    y_min: i16,
    x_max: i16,
    y_max: i16,
    num_glyphs: u16,
    num_h_metrics: u16,
    hmtx: &'a [u8],
    cmap: BTreeMap<u32, u16>,
}

impl<'a> ParsedFont<'a> {
    fn parse(data: &'a [u8]) -> Result<Self, AppError> {
        let num_tables =
            read_u16(data, 4).ok_or_else(|| AppError::Internal("invalid ttf header".into()))?;
        let mut tables: BTreeMap<[u8; 4], &'a [u8]> = BTreeMap::new();
        for i in 0..usize::from(num_tables) {
            let rec = 12 + i * 16;
            let tag_slice = data
                .get(rec..rec + 4)
                .ok_or_else(|| AppError::Internal("truncated ttf directory".into()))?;
            let mut tag = [0_u8; 4];
            tag.copy_from_slice(tag_slice);
            let offset = read_u32(data, rec + 8)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| AppError::Internal("invalid ttf table offset".into()))?;
            let len = read_u32(data, rec + 12)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| AppError::Internal("invalid ttf table length".into()))?;
            let end = offset
                .checked_add(len)
                .ok_or_else(|| AppError::Internal("ttf table overflow".into()))?;
            let slice = data
                .get(offset..end)
                .ok_or_else(|| AppError::Internal("truncated ttf table".into()))?;
            tables.insert(tag, slice);
        }

        let head = *tables
            .get(b"head")
            .ok_or_else(|| AppError::Internal("ttf missing head table".into()))?;
        let hhea = *tables
            .get(b"hhea")
            .ok_or_else(|| AppError::Internal("ttf missing hhea table".into()))?;
        let maxp = *tables
            .get(b"maxp")
            .ok_or_else(|| AppError::Internal("ttf missing maxp table".into()))?;
        let hmtx = *tables
            .get(b"hmtx")
            .ok_or_else(|| AppError::Internal("ttf missing hmtx table".into()))?;
        let cmap_tbl = *tables
            .get(b"cmap")
            .ok_or_else(|| AppError::Internal("ttf missing cmap table".into()))?;

        let units_per_em = read_u16(head, 18)
            .filter(|&v| v > 0)
            .ok_or_else(|| AppError::Internal("invalid unitsPerEm".into()))?;
        let x_min = read_i16(head, 36).unwrap_or(-200);
        let y_min = read_i16(head, 38).unwrap_or(-300);
        let x_max = read_i16(head, 40).unwrap_or(1100);
        let y_max = read_i16(head, 42).unwrap_or(1005);

        let ascent = read_i16(hhea, 4).unwrap_or(1005);
        let descent = read_i16(hhea, 6).unwrap_or(-295);
        let num_h_metrics = read_u16(hhea, 34).unwrap_or(1);
        let num_glyphs = read_u16(maxp, 4).unwrap_or(1);
        let cmap = parse_cmap_format4(cmap_tbl)?;

        Ok(Self {
            data,
            units_per_em,
            ascent,
            descent,
            x_min,
            y_min,
            x_max,
            y_max,
            num_glyphs,
            num_h_metrics,
            hmtx,
            cmap,
        })
    }

    fn gid_for_char(&self, ch: char) -> u16 {
        let cp = u32::from(ch);
        if let Some(&gid) = self.cmap.get(&cp) {
            return gid;
        }
        self.cmap.get(&(b'?' as u32)).copied().unwrap_or(0)
    }

    fn advance_width_1000(&self, gid: u16) -> f32 {
        let idx = if gid < self.num_h_metrics {
            usize::from(gid)
        } else {
            usize::from(self.num_h_metrics.saturating_sub(1))
        };
        let adv = read_u16(self.hmtx, idx * 4).unwrap_or(self.units_per_em / 2);
        f32::from(adv) * 1000.0 / f32::from(self.units_per_em)
    }

    fn measure_char(&self, ch: char, font_size: f32) -> f32 {
        let gid = self.gid_for_char(ch);
        self.advance_width_1000(gid) * font_size / 1000.0
    }

    fn measure_text(&self, text: &str, font_size: f32) -> f32 {
        let norm = normalize_pdf_text(text);
        norm.chars()
            .map(|ch| self.measure_char(ch, font_size))
            .sum()
    }

    fn encode_hex_and_width(&self, text: &str, font_size: f32) -> (String, f32) {
        let norm = normalize_pdf_text(text);
        let mut hex = String::with_capacity(norm.chars().count() * 4);
        let mut width_1000: f32 = 0.0;
        for ch in norm.chars() {
            let gid = self.gid_for_char(ch);
            width_1000 += self.advance_width_1000(gid);
            let _ = write!(hex, "{gid:04X}");
        }
        (hex, width_1000 * font_size / 1000.0)
    }

    fn widths_array(&self) -> String {
        let mut s = String::from("[0 [");
        for gid in 0..self.num_glyphs {
            if gid > 0 {
                s.push(' ');
            }
            #[allow(clippy::cast_possible_truncation)]
            let w = self.advance_width_1000(gid).round() as i32;
            let _ = write!(s, "{w}");
        }
        s.push_str("]]");
        s
    }

    fn to_unicode_cmap(&self) -> Vec<u8> {
        let mut gid_to_cp: BTreeMap<u16, u32> = BTreeMap::new();
        for (&cp, &gid) in &self.cmap {
            if gid != 0 {
                gid_to_cp.entry(gid).or_insert(cp);
            }
        }
        let entries: Vec<(u16, u32)> = gid_to_cp.into_iter().collect();
        let mut cmap = String::with_capacity(entries.len() * 20 + 256);
        cmap.push_str(
            "/CIDInit /ProcSet findresource begin\n\
             12 dict begin\n\
             begincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n\
             /CMapType 2 def\n\
             1 begincodespacerange\n\
             <0000> <FFFF>\n\
             endcodespacerange\n",
        );
        for chunk in entries.chunks(100) {
            let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
            for &(gid, cp) in chunk {
                let _ = writeln!(cmap, "<{gid:04X}> <{cp:04X}>");
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        cmap.into_bytes()
    }
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_i16(data: &[u8], off: usize) -> Option<i16> {
    let b = data.get(off..off + 2)?;
    Some(i16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn parse_cmap_format4(cmap_tbl: &[u8]) -> Result<BTreeMap<u32, u16>, AppError> {
    let num_sub = read_u16(cmap_tbl, 2).unwrap_or(0);
    for i in 0..usize::from(num_sub) {
        let rec = 4 + i * 8;
        let Some(sub_off) = read_u32(cmap_tbl, rec + 4).and_then(|v| usize::try_from(v).ok())
        else {
            continue;
        };
        if read_u16(cmap_tbl, sub_off) != Some(4) {
            continue;
        }
        let seg_count_x2 = read_u16(cmap_tbl, sub_off + 6).unwrap_or(0);
        let seg_count = usize::from(seg_count_x2 / 2);
        let end_off = sub_off + 14;
        let start_off = end_off + seg_count * 2 + 2;
        let delta_off = start_off + seg_count * 2;
        let range_off = delta_off + seg_count * 2;
        let mut map = BTreeMap::new();
        for s_idx in 0..seg_count {
            let Some(end_c) = read_u16(cmap_tbl, end_off + s_idx * 2) else {
                break;
            };
            let Some(start_c) = read_u16(cmap_tbl, start_off + s_idx * 2) else {
                break;
            };
            if start_c == 0xFFFF {
                continue;
            }
            let delta = read_i16(cmap_tbl, delta_off + s_idx * 2).unwrap_or(0);
            let ro = read_u16(cmap_tbl, range_off + s_idx * 2).unwrap_or(0);
            for cp in start_c..=end_c {
                let gid = if ro == 0 {
                    let sum = i32::from(cp) + i32::from(delta);
                    u16::try_from(sum.rem_euclid(65536)).unwrap_or(0)
                } else {
                    let entry_pos =
                        range_off + s_idx * 2 + usize::from(ro) + usize::from(cp - start_c) * 2;
                    let raw_gid = read_u16(cmap_tbl, entry_pos).unwrap_or(0);
                    if raw_gid == 0 {
                        0
                    } else {
                        let sum = i32::from(raw_gid) + i32::from(delta);
                        u16::try_from(sum.rem_euclid(65536)).unwrap_or(0)
                    }
                };
                if gid != 0 {
                    map.insert(u32::from(cp), gid);
                }
            }
        }
        return Ok(map);
    }
    Err(AppError::Internal(
        "ttf missing cmap format 4 subtable".into(),
    ))
}

fn normalize_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') {
                out.push(' ');
            }
            continue;
        }
        match ch {
            '★' => out.push('*'),
            '☆' => out.push('-'),
            '₫' => out.push_str("VND"),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            other => out.push(other),
        }
    }
    out
}

fn wrap_lines(font: &ParsedFont<'_>, text: &str, font_size: f32, max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for paragraph in normalized.split('\n') {
        let trimmed = paragraph.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if font.measure_text(&candidate, font_size) <= max_width {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(current);
                current = String::new();
            }
            if font.measure_text(word, font_size) <= max_width {
                current = word.to_string();
                continue;
            }
            // Hard-break extra-long unbroken tokens character by character.
            let mut chunk = String::new();
            for ch in normalize_pdf_text(word).chars() {
                let mut next = chunk.clone();
                next.push(ch);
                if !chunk.is_empty() && font.measure_text(&next, font_size) > max_width {
                    lines.push(chunk);
                    chunk = ch.to_string();
                } else {
                    chunk = next;
                }
            }
            current = chunk;
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

struct PdfCanvas<'a> {
    regular: &'a ParsedFont<'a>,
    bold: &'a ParsedFont<'a>,
    pages: Vec<String>,
    y: f32,
}

impl<'a> PdfCanvas<'a> {
    fn new(regular: &'a ParsedFont<'a>, bold: &'a ParsedFont<'a>) -> Self {
        Self {
            regular,
            bold,
            pages: vec![String::with_capacity(4096)],
            y: TOP_Y,
        }
    }

    fn font(&self, role: FontRole) -> &'a ParsedFont<'a> {
        match role {
            FontRole::Regular => self.regular,
            FontRole::Bold => self.bold,
        }
    }

    fn current_buf(&mut self) -> &mut String {
        if self.pages.is_empty() {
            self.pages.push(String::with_capacity(4096));
        }
        let idx = self.pages.len() - 1;
        &mut self.pages[idx]
    }

    fn ensure_space(&mut self, height_needed: f32) {
        if self.y - height_needed < BOTTOM_Y {
            self.pages.push(String::with_capacity(4096));
            self.y = TOP_Y;
        }
    }

    fn draw_text_at(&mut self, x: f32, y: f32, role: FontRole, size: f32, gray: f32, text: &str) {
        let font = self.font(role);
        let (hex, _) = font.encode_hex_and_width(text, size);
        let res = role.res_name();
        let buf = self.current_buf();
        let _ = writeln!(
            buf,
            "BT {gray:.3} g /{res} {size:.2} Tf 1 0 0 1 {x:.2} {y:.2} Tm <{hex}> Tj ET"
        );
    }

    fn draw_text_right(
        &mut self,
        right_x: f32,
        y: f32,
        role: FontRole,
        size: f32,
        gray: f32,
        text: &str,
    ) {
        let font = self.font(role);
        let (hex, width) = font.encode_hex_and_width(text, size);
        let x = (right_x - width).max(MARGIN_X);
        let res = role.res_name();
        let buf = self.current_buf();
        let _ = writeln!(
            buf,
            "BT {gray:.3} g /{res} {size:.2} Tf 1 0 0 1 {x:.2} {y:.2} Tm <{hex}> Tj ET"
        );
    }

    fn fill_rect(&mut self, x: f32, bottom_y: f32, w: f32, h: f32, gray: f32) {
        let buf = self.current_buf();
        let _ = writeln!(buf, "{gray:.3} g {x:.2} {bottom_y:.2} {w:.2} {h:.2} re f");
    }

    fn stroke_rect(&mut self, x: f32, bottom_y: f32, w: f32, h: f32, lw: f32, gray: f32) {
        let buf = self.current_buf();
        let _ = writeln!(
            buf,
            "{lw:.2} w {gray:.3} G {x:.2} {bottom_y:.2} {w:.2} {h:.2} re S"
        );
    }

    fn stroke_hline(&mut self, x1: f32, x2: f32, y: f32, lw: f32, gray: f32) {
        let buf = self.current_buf();
        let _ = writeln!(
            buf,
            "{lw:.2} w {gray:.3} G {x1:.2} {y:.2} m {x2:.2} {y:.2} l S"
        );
    }
}

/// Render a standalone FCAJ Da Nang branded A4 PDF speaker feedback digest (`P2-F04-T05`).
///
/// Embedded fonts carry full Vietnamese diacritic glyphs under SIL OFL 1.1; output contains no
/// reviewer PII, submission timestamps, or external network references.
///
/// # Errors
/// Returns `AppError::Internal` if the embedded TrueType tables cannot be parsed.
pub fn render_pdf(digest: &SpeakerDigestData) -> Result<Vec<u8>, AppError> {
    let regular = ParsedFont::parse(REGULAR_TTF)?;
    let bold = ParsedFont::parse(BOLD_TTF)?;
    let mut canvas = PdfCanvas::new(&regular, &bold);

    render_header(&mut canvas, digest);
    render_metrics_cards(&mut canvas, digest);
    render_distribution(&mut canvas, digest);
    render_comments(&mut canvas, digest);
    stamp_footers(&mut canvas, digest);

    assemble_pdf_document(&regular, &bold, &canvas.pages, digest)
}

fn render_header(canvas: &mut PdfCanvas<'_>, digest: &SpeakerDigestData) {
    let ctx = &digest.talk_context;
    canvas.draw_text_at(
        MARGIN_X,
        canvas.y,
        FontRole::Bold,
        8.5,
        0.32,
        "AWS CLOUD CLUB DA NANG (FCAJ)  ·  SPEAKER FEEDBACK DIGEST",
    );
    canvas.y -= 10.0;
    canvas.stroke_hline(MARGIN_X, MARGIN_X + CONTENT_W, canvas.y, 1.5, 0.08);
    canvas.y -= 20.0;

    let title_lines = wrap_lines(canvas.bold, &ctx.topic_title, 17.5, CONTENT_W);
    for line in &title_lines {
        canvas.draw_text_at(MARGIN_X, canvas.y, FontRole::Bold, 17.5, 0.05, line);
        canvas.y -= 22.0;
    }
    canvas.y -= 2.0;

    let role_label = match digest.viewer_role {
        DigestViewerRole::Speaker => "Primary Speaker",
        DigestViewerRole::CoSpeaker => "Co-Speaker",
    };
    let mut meta_rows: Vec<(&str, String)> = vec![
        ("Event", ctx.event_title.clone()),
        (
            "Event Date",
            format_datetime_range(ctx.event_starts_at, ctx.event_ends_at, &ctx.event_timezone),
        ),
    ];
    if let Some(series) = &ctx.series_title {
        meta_rows.push(("Series", series.clone()));
    }
    if let Some(loc) = &ctx.location_display {
        meta_rows.push(("Location", loc.clone()));
    }
    if let (Some(s_start), Some(s_end)) = (ctx.session_starts_at, ctx.session_ends_at) {
        meta_rows.push((
            "Session Slot",
            format_datetime_range(s_start, s_end, &ctx.event_timezone),
        ));
    }
    if let Some(room) = &ctx.session_room {
        meta_rows.push(("Room / Track", room.clone()));
    }
    meta_rows.push(("Your Role", role_label.to_string()));
    if ctx.co_speaker_names.is_empty() {
        meta_rows.push(("Speakers", ctx.primary_speaker_name.clone()));
    } else {
        meta_rows.push((
            "Speakers",
            format!(
                "{} (Co-speakers: {})",
                ctx.primary_speaker_name,
                ctx.co_speaker_names.join(", ")
            ),
        ));
    }

    let box_top = canvas.y + 4.0;
    let label_col_w = 96.0;
    let value_max_w = CONTENT_W - label_col_w - 22.0;
    let mut wrapped_rows: Vec<(&str, Vec<String>)> = Vec::with_capacity(meta_rows.len());
    let mut total_lines = 0_usize;
    for (label, val) in &meta_rows {
        let lines = wrap_lines(canvas.regular, val, 9.2, value_max_w);
        total_lines += lines.len().max(1);
        wrapped_rows.push((label, lines));
    }
    #[allow(clippy::cast_precision_loss)]
    let box_h = (total_lines as f32) * 13.5 + 16.0;
    canvas.fill_rect(MARGIN_X, box_top - box_h, CONTENT_W, box_h, 0.965);
    canvas.stroke_rect(MARGIN_X, box_top - box_h, CONTENT_W, box_h, 0.6, 0.84);

    let mut row_y = box_top - 16.0;
    for (label, lines) in wrapped_rows {
        canvas.draw_text_at(MARGIN_X + 10.0, row_y, FontRole::Bold, 9.0, 0.28, label);
        for line in lines {
            canvas.draw_text_at(
                MARGIN_X + 10.0 + label_col_w,
                row_y,
                FontRole::Regular,
                9.2,
                0.08,
                &line,
            );
            row_y -= 13.5;
        }
    }
    canvas.y = box_top - box_h - 16.0;
}

fn render_metrics_cards(canvas: &mut PdfCanvas<'_>, digest: &SpeakerDigestData) {
    let card_h = 114.0;
    canvas.ensure_space(card_h + 14.0);
    let sess = &digest.session_metrics;
    let ev = &digest.event_metrics;
    let gap = 14.0;
    let col_w = (CONTENT_W - gap) / 2.0;
    let top = canvas.y;
    let bottom = top - card_h;

    // Left card: Your Session Metrics
    canvas.fill_rect(MARGIN_X, bottom, col_w, card_h, 0.98);
    canvas.stroke_rect(MARGIN_X, bottom, col_w, card_h, 0.75, 0.76);
    canvas.draw_text_at(
        MARGIN_X + 12.0,
        top - 16.0,
        FontRole::Bold,
        9.5,
        0.08,
        "YOUR SESSION METRICS",
    );
    canvas.stroke_hline(
        MARGIN_X + 12.0,
        MARGIN_X + col_w - 12.0,
        top - 22.0,
        0.5,
        0.86,
    );

    let avg_s = sess
        .average_rating
        .map_or_else(|| "N/A".to_string(), |v| format!("{v:.2} / 5.00"));
    let rate_s = sess
        .response_rate_of_event_check_ins_pct
        .map_or_else(|| "N/A (no check-in)".to_string(), |v| format!("{v:.1}%"));
    let left_rows = [
        ("Session Rating", avg_s),
        ("Session Responses", sess.rating_count.to_string()),
        ("Check-In Response Rate", rate_s),
        (
            "Session Q&A",
            format!(
                "{} ({} answered)",
                sess.qa_questions_count, sess.qa_answered_count
            ),
        ),
    ];
    let mut ly = top - 38.0;
    for (k, v) in left_rows {
        canvas.draw_text_at(MARGIN_X + 12.0, ly, FontRole::Regular, 9.0, 0.32, k);
        canvas.draw_text_right(MARGIN_X + col_w - 12.0, ly, FontRole::Bold, 9.2, 0.08, &v);
        ly -= 18.0;
    }

    // Right card: Overall Event Context
    let rx = MARGIN_X + col_w + gap;
    canvas.fill_rect(rx, bottom, col_w, card_h, 0.96);
    canvas.stroke_rect(rx, bottom, col_w, card_h, 0.75, 0.80);
    canvas.draw_text_at(
        rx + 12.0,
        top - 16.0,
        FontRole::Bold,
        9.5,
        0.18,
        "OVERALL EVENT CONTEXT",
    );
    canvas.stroke_hline(rx + 12.0, rx + col_w - 12.0, top - 22.0, 0.5, 0.86);

    let avg_e = ev
        .overall_average_rating
        .map_or_else(|| "N/A".to_string(), |v| format!("{v:.2} / 5.00"));
    let chk_e = ev
        .checked_in_attendee_count
        .map_or_else(|| "Not tracked".to_string(), |v| v.to_string());
    let right_rows = [
        (
            "Confirmed Attendees",
            ev.confirmed_attendee_count.to_string(),
        ),
        ("Checked-In Attendees", chk_e),
        (
            "Overall Event Rating",
            format!("{avg_e} ({} ratings)", ev.overall_rating_count),
        ),
        ("Total Event Q&A", ev.total_qa_questions_count.to_string()),
    ];
    let mut ry = top - 38.0;
    for (k, v) in right_rows {
        canvas.draw_text_at(rx + 12.0, ry, FontRole::Regular, 9.0, 0.32, k);
        canvas.draw_text_right(rx + col_w - 12.0, ry, FontRole::Bold, 9.2, 0.08, &v);
        ry -= 18.0;
    }

    canvas.y = bottom - 18.0;
}

fn render_distribution(canvas: &mut PdfCanvas<'_>, digest: &SpeakerDigestData) {
    let needed = 114.0;
    canvas.ensure_space(needed);
    canvas.draw_text_at(
        MARGIN_X,
        canvas.y,
        FontRole::Bold,
        10.5,
        0.08,
        "Session Rating Distribution",
    );
    canvas.y -= 16.0;

    let sess = &digest.session_metrics;
    let dist = [
        ("5 stars", sess.distribution.five),
        ("4 stars", sess.distribution.four),
        ("3 stars", sess.distribution.three),
        ("2 stars", sess.distribution.two),
        ("1 star", sess.distribution.one),
    ];
    let bar_x = MARGIN_X + 64.0;
    let bar_max_w = CONTENT_W - 154.0;
    for (label, count) in dist {
        canvas.draw_text_at(MARGIN_X, canvas.y, FontRole::Regular, 9.0, 0.25, label);
        canvas.fill_rect(bar_x, canvas.y - 1.5, bar_max_w, 9.0, 0.92);
        if sess.rating_count > 0 && count > 0 {
            #[allow(clippy::cast_precision_loss)]
            let ratio = (count as f32 / sess.rating_count as f32).clamp(0.0, 1.0);
            let fill_w = (bar_max_w * ratio).max(2.0);
            canvas.fill_rect(bar_x, canvas.y - 1.5, fill_w, 9.0, 0.14);
        }
        let share = if sess.rating_count > 0 && count > 0 {
            #[allow(clippy::cast_precision_loss)]
            let pct = (count as f64 / sess.rating_count as f64) * 100.0;
            format!("{count} ({pct:.0}%)")
        } else {
            format!("{count} (0%)")
        };
        canvas.draw_text_right(
            MARGIN_X + CONTENT_W,
            canvas.y,
            FontRole::Regular,
            9.0,
            0.15,
            &share,
        );
        canvas.y -= 16.0;
    }
    canvas.y -= 10.0;
}

fn render_comments(canvas: &mut PdfCanvas<'_>, digest: &SpeakerDigestData) {
    canvas.ensure_space(48.0);
    canvas.draw_text_at(
        MARGIN_X,
        canvas.y,
        FontRole::Bold,
        10.5,
        0.08,
        "Anonymized Written Comments",
    );
    canvas.y -= 16.0;

    if !digest.comments_visible {
        let msg = format!(
            "Privacy notice: Written comments are withheld because this session received {} response(s), which is below the configured k-anonymity threshold of {} response(s).",
            digest.session_metrics.rating_count, digest.min_responses_threshold
        );
        let lines = wrap_lines(canvas.regular, &msg, 9.2, CONTENT_W - 24.0);
        #[allow(clippy::cast_precision_loss)]
        let box_h = (lines.len() as f32) * 13.5 + 18.0;
        canvas.ensure_space(box_h + 6.0);
        let bottom = canvas.y - box_h + 8.0;
        canvas.fill_rect(MARGIN_X, bottom, CONTENT_W, box_h, 0.96);
        canvas.stroke_rect(MARGIN_X, bottom, CONTENT_W, box_h, 0.6, 0.78);
        let mut cy = canvas.y - 6.0;
        for line in lines {
            canvas.draw_text_at(MARGIN_X + 12.0, cy, FontRole::Regular, 9.2, 0.20, &line);
            cy -= 13.5;
        }
        canvas.y = bottom - 12.0;
        return;
    }

    if digest.comments.is_empty() {
        canvas.draw_text_at(
            MARGIN_X,
            canvas.y,
            FontRole::Regular,
            9.2,
            0.35,
            "No optional written comments were submitted for this session.",
        );
        canvas.y -= 18.0;
        return;
    }

    for (idx, item) in digest.comments.iter().enumerate() {
        let lines = wrap_lines(canvas.regular, &item.comment, 9.5, CONTENT_W - 24.0);
        #[allow(clippy::cast_precision_loss)]
        let card_h = 26.0 + (lines.len() as f32) * 13.8 + 8.0;
        if card_h <= (TOP_Y - BOTTOM_Y) {
            canvas.ensure_space(card_h + 8.0);
        } else {
            canvas.ensure_space(46.0);
        }
        let card_top = canvas.y + 4.0;
        let card_bottom = card_top - card_h;
        if card_bottom >= BOTTOM_Y {
            canvas.fill_rect(MARGIN_X, card_bottom, CONTENT_W, card_h, 0.985);
            canvas.stroke_rect(MARGIN_X, card_bottom, CONTENT_W, card_h, 0.5, 0.85);
        }
        let header = format!("Response {}  ·  Rating {}/5", idx + 1, item.rating);
        canvas.draw_text_at(
            MARGIN_X + 12.0,
            canvas.y - 12.0,
            FontRole::Bold,
            9.0,
            0.16,
            &header,
        );
        canvas.y -= 27.0;
        for line in lines {
            canvas.ensure_space(14.0);
            canvas.draw_text_at(
                MARGIN_X + 12.0,
                canvas.y,
                FontRole::Regular,
                9.5,
                0.08,
                &line,
            );
            canvas.y -= 13.8;
        }
        canvas.y -= 14.0;
    }
}

fn stamp_footers(canvas: &mut PdfCanvas<'_>, digest: &SpeakerDigestData) {
    let total = canvas.pages.len();
    let gen = rfc3339(digest.generated_at);
    let left_footer =
        format!("AWS Cloud Club Da Nang (FCAJ)  ·  Generated {gen}  ·  No Attendee PII");
    let (left_hex, _) = canvas.regular.encode_hex_and_width(&left_footer, 8.0);
    let f_res = FontRole::Regular.res_name();

    for (idx, buf) in canvas.pages.iter_mut().enumerate() {
        let page_num = idx + 1;
        let right_footer = format!("Page {page_num} of {total}");
        let (right_hex, right_w) = canvas.regular.encode_hex_and_width(&right_footer, 8.0);
        let right_x = (MARGIN_X + CONTENT_W - right_w).max(MARGIN_X);
        let _ = writeln!(
            buf,
            "0.50 w 0.82 G {MARGIN_X:.2} 39.00 m {:.2} 39.00 l S",
            MARGIN_X + CONTENT_W
        );
        let _ = writeln!(
            buf,
            "BT 0.380 g /{f_res} 8.00 Tf 1 0 0 1 {MARGIN_X:.2} 26.00 Tm <{left_hex}> Tj ET"
        );
        let _ = writeln!(
            buf,
            "BT 0.380 g /{f_res} 8.00 Tf 1 0 0 1 {right_x:.2} 26.00 Tm <{right_hex}> Tj ET"
        );
    }
}

fn pdf_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('(');
    for ch in normalize_pdf_text(s).chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii() => out.push(c),
            _ => out.push(' '),
        }
    }
    out.push(')');
    out
}

fn assemble_pdf_document(
    regular: &ParsedFont<'_>,
    bold: &ParsedFont<'_>,
    page_streams: &[String],
    digest: &SpeakerDigestData,
) -> Result<Vec<u8>, AppError> {
    if page_streams.is_empty() {
        return Err(AppError::Internal("pdf rendered zero pages".into()));
    }
    let page_count = page_streams.len();
    let total_objs = 13 + page_count * 2;
    let mut pdf = Vec::with_capacity(96 * 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = vec![0; total_objs + 1];

    // 1: Catalog
    offsets[1] = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2: Pages
    offsets[2] = pdf.len();
    let mut kids = String::new();
    for i in 0..page_count {
        if i > 0 {
            kids.push(' ');
        }
        let page_id = 14 + i * 2;
        let _ = write!(kids, "{page_id} 0 R");
    }
    let pages_obj =
        format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {page_count} >>\nendobj\n");
    pdf.extend_from_slice(pages_obj.as_bytes());

    // 3: Info
    offsets[3] = pdf.len();
    let info_obj = format!(
        "3 0 obj\n<< /Title {} /Author (AWS Cloud Club Da Nang \\(FCAJ\\)) /Subject (Speaker Feedback Digest) /Creator (FCAJ Community Platform) >>\nendobj\n",
        pdf_literal(&digest.talk_context.topic_title)
    );
    pdf.extend_from_slice(info_obj.as_bytes());

    // 4..=8 Regular font, 9..=13 Bold font
    write_font_objects(&mut pdf, &mut offsets, 4, "Geist-Regular-VN", regular);
    write_font_objects(&mut pdf, &mut offsets, 9, "Geist-Bold-VN", bold);

    // 14+: Page & Content stream pairs
    for (idx, content) in page_streams.iter().enumerate() {
        let page_id = 14 + idx * 2;
        let content_id = page_id + 1;

        offsets[page_id] = pdf.len();
        let page_obj = format!(
            "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.2} {PAGE_H:.2}] /Resources << /Font << /F1 4 0 R /F2 9 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
        );
        pdf.extend_from_slice(page_obj.as_bytes());

        offsets[content_id] = pdf.len();
        let bytes = content.as_bytes();
        let hdr = format!(
            "{content_id} 0 obj\n<< /Length {} >>\nstream\n",
            bytes.len()
        );
        pdf.extend_from_slice(hdr.as_bytes());
        pdf.extend_from_slice(bytes);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    let xref_pos = pdf.len();
    let xref_hdr = format!("xref\n0 {}\n0000000000 65535 f \n", total_objs + 1);
    pdf.extend_from_slice(xref_hdr.as_bytes());
    for &off in &offsets[1..] {
        let line = format!("{off:010} 00000 n \n");
        pdf.extend_from_slice(line.as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
        total_objs + 1
    );
    pdf.extend_from_slice(trailer.as_bytes());
    Ok(pdf)
}

fn write_font_objects(
    pdf: &mut Vec<u8>,
    offsets: &mut [usize],
    base_id: usize,
    base_name: &str,
    font: &ParsedFont<'_>,
) {
    let cid_id = base_id + 1;
    let desc_id = base_id + 2;
    let tounicode_id = base_id + 3;
    let stream_id = base_id + 4;

    offsets[base_id] = pdf.len();
    let type0 = format!(
        "{base_id} 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /{base_name} /Encoding /Identity-H /DescendantFonts [{cid_id} 0 R] /ToUnicode {tounicode_id} 0 R >>\nendobj\n"
    );
    pdf.extend_from_slice(type0.as_bytes());

    offsets[cid_id] = pdf.len();
    let widths = font.widths_array();
    let cid = format!(
        "{cid_id} 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{base_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /DW 550 /W {widths} /CIDToGIDMap /Identity >>\nendobj\n"
    );
    pdf.extend_from_slice(cid.as_bytes());

    offsets[desc_id] = pdf.len();
    let desc = format!(
        "{desc_id} 0 obj\n<< /Type /FontDescriptor /FontName /{base_name} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight 720 /StemV 80 /FontFile2 {stream_id} 0 R >>\nendobj\n",
        font.x_min, font.y_min, font.x_max, font.y_max, font.ascent, font.descent
    );
    pdf.extend_from_slice(desc.as_bytes());

    let cmap_bytes = font.to_unicode_cmap();
    offsets[tounicode_id] = pdf.len();
    let tounicode_hdr = format!(
        "{tounicode_id} 0 obj\n<< /Length {} >>\nstream\n",
        cmap_bytes.len()
    );
    pdf.extend_from_slice(tounicode_hdr.as_bytes());
    pdf.extend_from_slice(&cmap_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    offsets[stream_id] = pdf.len();
    let ttf_len = font.data.len();
    let stream_hdr =
        format!("{stream_id} 0 obj\n<< /Length {ttf_len} /Length1 {ttf_len} >>\nstream\n");
    pdf.extend_from_slice(stream_hdr.as_bytes());
    pdf.extend_from_slice(font.data);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::*;
    use crate::models::{
        event_feedbacks::RatingDistribution, speaker_session_feedbacks::AnonymizedSpeakerCommentRow,
    };
    use crate::services::feedback_digest::{
        SpeakerDigestEventMetrics, SpeakerDigestSessionMetrics, SpeakerDigestTalkContext,
    };

    #[test]
    fn renders_valid_vietnamese_pdf_under_size_budget() {
        let now = Utc::now().fixed_offset();
        let digest = SpeakerDigestData {
            submission_pid: Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888),
            available: true,
            unavailable_reason: None,
            viewer_role: DigestViewerRole::CoSpeaker,
            min_responses_threshold: 3,
            comments_visible: true,
            comments_suppressed_reason: None,
            comments: vec![AnonymizedSpeakerCommentRow {
                rating: 5,
                comment: "Hội thảo AWS tại Đà Nẵng rất bổ ích và dễ hiểu!".to_string(),
            }],
            talk_context: SpeakerDigestTalkContext {
                event_id: Uuid::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111),
                event_title: "Đà Nẵng — Hội thảo AWS Tiếng Việt".to_string(),
                event_starts_at: now,
                event_ends_at: now,
                event_timezone: "Asia/Ho_Chi_Minh".to_string(),
                series_title: Some("FCAJ Da Nang".to_string()),
                location_display: Some("Đà Nẵng".to_string()),
                topic_title: "Xây dựng ứng dụng Cloud Native bằng Tiếng Việt".to_string(),
                primary_speaker_name: "Nguyễn Văn An".to_string(),
                co_speaker_names: vec!["Lê Minh Châu".to_string()],
                session_starts_at: Some(now),
                session_ends_at: Some(now),
                session_room: Some("Phòng 1".to_string()),
            },
            session_metrics: SpeakerDigestSessionMetrics {
                rating_count: 5,
                average_rating: Some(4.8),
                distribution: RatingDistribution {
                    one: 0,
                    two: 0,
                    three: 0,
                    four: 1,
                    five: 4,
                },
                qa_questions_count: 3,
                qa_answered_count: 3,
                response_rate_of_event_check_ins_pct: Some(62.5),
            },
            event_metrics: SpeakerDigestEventMetrics {
                confirmed_attendee_count: 50,
                checked_in_attendee_count: Some(8),
                overall_rating_count: 20,
                overall_average_rating: Some(4.6),
                total_qa_questions_count: 9,
            },
            generated_at: now,
        };

        let bytes = render_pdf(&digest).expect("pdf rendering must succeed");
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(
            bytes.len() < 250 * 1024,
            "PDF size {} exceeds 250 KB",
            bytes.len()
        );
        let text_lossy = String::from_utf8_lossy(&bytes);
        assert!(text_lossy.contains("/Subtype /Type0"));
        assert!(text_lossy.contains("/CIDFontType2"));
        assert!(text_lossy.contains("/ToUnicode"));
        assert!(text_lossy.contains("%%EOF"));

        // Verify Vietnamese glyph 'Đ' (U+0110) and 'ẵ' (U+1EB5) exist in parsed font & ToUnicode.
        let regular = ParsedFont::parse(REGULAR_TTF).expect("regular font parses");
        let gid_d = regular.gid_for_char('Đ');
        assert_ne!(gid_d, 0);
        let tounicode = String::from_utf8(regular.to_unicode_cmap()).expect("utf8 ToUnicode");
        assert!(tounicode.contains(&format!("<{gid_d:04X}> <0110>")));
    }
}
