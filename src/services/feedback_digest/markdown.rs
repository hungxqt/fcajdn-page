//! Deterministic, Markdown-injection-safe speaker feedback digest renderer (`P2-F04`).

use std::fmt::Write as _;

use chrono::{DateTime, FixedOffset};

use crate::views::common::rfc3339;

use super::{DigestViewerRole, SpeakerDigestData};

/// Build a safe `Content-Disposition` filename (`feedback-digest-<event>-<topic>.<ext>`).
///
/// Output strictly uses lowercase ASCII `[a-z0-9.-]` so headers cannot be split or injected.
#[must_use]
pub fn build_digest_filename(digest: &SpeakerDigestData, ext: &str) -> String {
    let clean_ext = if ext == "pdf" { "pdf" } else { "md" };
    let event_slug = slugify_ascii(&digest.talk_context.event_title, 36);
    let topic_slug = slugify_ascii(&digest.talk_context.topic_title, 36);
    let event_part = if event_slug.is_empty() {
        digest.talk_context.event_id.simple().to_string()
    } else {
        event_slug
    };
    let topic_part = if topic_slug.is_empty() {
        digest.submission_pid.simple().to_string()
    } else {
        topic_slug
    };
    format!("feedback-digest-{event_part}-{topic_part}.{clean_ext}")
}

/// Render the FCAJ Da Nang branded Markdown speaker feedback digest (`P2-F04-T04`).
///
/// Output is deterministic for the same input `SpeakerDigestData`, preserves strict separation
/// between session-level and event-level metrics, omits all attendee PII and submission
/// timestamps, and neutralizes embedded Markdown links/images/HTML inside untrusted fields.
#[must_use]
pub fn render_markdown(digest: &SpeakerDigestData) -> String {
    let mut out = String::with_capacity(4096);
    let ctx = &digest.talk_context;
    let sess = &digest.session_metrics;
    let ev = &digest.event_metrics;

    let _ = writeln!(
        out,
        "# AWS Cloud Club Da Nang (FCAJ) — Speaker Feedback Digest"
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "**{}**", escape_md_inline(&ctx.topic_title));
    let _ = writeln!(out);
    let _ = writeln!(out, "- **Event:** {}", escape_md_inline(&ctx.event_title));
    if let Some(series) = &ctx.series_title {
        let _ = writeln!(out, "- **Series:** {}", escape_md_inline(series));
    }
    let _ = writeln!(
        out,
        "- **Event Schedule:** {}",
        format_datetime_range(ctx.event_starts_at, ctx.event_ends_at, &ctx.event_timezone)
    );
    if let Some(loc) = &ctx.location_display {
        let _ = writeln!(out, "- **Location:** {}", escape_md_inline(loc));
    }
    if let (Some(s_start), Some(s_end)) = (ctx.session_starts_at, ctx.session_ends_at) {
        let _ = writeln!(
            out,
            "- **Session Slot:** {}",
            format_datetime_range(s_start, s_end, &ctx.event_timezone)
        );
    }
    if let Some(room) = &ctx.session_room {
        let _ = writeln!(out, "- **Room / Track:** {}", escape_md_inline(room));
    }
    let role_label = match digest.viewer_role {
        DigestViewerRole::Speaker => "Primary Speaker",
        DigestViewerRole::CoSpeaker => "Co-Speaker",
    };
    let _ = writeln!(out, "- **Your Role:** {role_label}");
    let _ = writeln!(
        out,
        "- **Primary Speaker:** {}",
        escape_md_inline(&ctx.primary_speaker_name)
    );
    if !ctx.co_speaker_names.is_empty() {
        let joined: Vec<String> = ctx
            .co_speaker_names
            .iter()
            .map(|n| escape_md_inline(n))
            .collect();
        let _ = writeln!(out, "- **Co-Speakers:** {}", joined.join(", "));
    }
    let _ = writeln!(
        out,
        "- **Generated (UTC):** {}",
        rfc3339(digest.generated_at)
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "## Your Session Metrics");
    let _ = writeln!(out);
    let avg_session = sess
        .average_rating
        .map_or_else(|| "N/A".to_string(), |v| format!("{v:.2} / 5.00"));
    let response_rate = sess.response_rate_of_event_check_ins_pct.map_or_else(
        || "Not available (check-in tracking not recorded)".to_string(),
        |pct| format!("{pct:.1}% of checked-in attendees"),
    );
    let _ = writeln!(out, "| Metric | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(out, "| Session Average Rating | {avg_session} |");
    let _ = writeln!(out, "| Session Responses | {} |", sess.rating_count);
    let _ = writeln!(out, "| Session Response Rate | {response_rate} |");
    let _ = writeln!(
        out,
        "| Session Q&A Questions | {} ({} answered) |",
        sess.qa_questions_count, sess.qa_answered_count
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "### Session Rating Distribution");
    let _ = writeln!(out);
    let _ = writeln!(out, "| Stars | Responses | Share | Distribution |");
    let _ = writeln!(out, "| --- | ---: | ---: | --- |");
    let dist = [
        (5, sess.distribution.five),
        (4, sess.distribution.four),
        (3, sess.distribution.three),
        (2, sess.distribution.two),
        (1, sess.distribution.one),
    ];
    for (stars, count) in dist {
        let pct = share_pct(count, sess.rating_count);
        let bar = ascii_bar(count, sess.rating_count, 10);
        let _ = writeln!(out, "| {stars} / 5 | {count} | {pct:.1}% | `{bar}` |");
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Overall Event Context");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "_Event-wide numbers below reflect overall event attendance and feedback, separate from your session metrics above._"
    );
    let _ = writeln!(out);
    let avg_event = ev
        .overall_average_rating
        .map_or_else(|| "N/A".to_string(), |v| format!("{v:.2} / 5.00"));
    let checked_in_label = ev
        .checked_in_attendee_count
        .map_or_else(|| "Not tracked".to_string(), |c| c.to_string());
    let _ = writeln!(out, "| Event Metric | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(
        out,
        "| Confirmed Attendees | {} |",
        ev.confirmed_attendee_count
    );
    let _ = writeln!(out, "| Checked-In Attendees | {checked_in_label} |");
    let _ = writeln!(
        out,
        "| Overall Event Rating | {avg_event} ({} ratings) |",
        ev.overall_rating_count
    );
    let _ = writeln!(
        out,
        "| Total Event Q&A Questions | {} |",
        ev.total_qa_questions_count
    );
    let _ = writeln!(out);

    let _ = writeln!(out, "## Anonymized Written Comments");
    let _ = writeln!(out);
    if digest.comments_visible {
        if digest.comments.is_empty() {
            let _ = writeln!(
                out,
                "This session reached the k-anonymity threshold ({} responses), and no optional written comments were left.",
                digest.min_responses_threshold
            );
        } else {
            let _ = writeln!(
                out,
                "Showing {} anonymized comment(s) ordered deterministically without submission timestamps or attendee identifiers.",
                digest.comments.len()
            );
            let _ = writeln!(out);
            for (idx, item) in digest.comments.iter().enumerate() {
                let _ = writeln!(out, "### Response {} — {}/5", idx + 1, item.rating);
                let _ = writeln!(out);
                for line in format_blockquote_lines(&item.comment) {
                    let _ = writeln!(out, "> {line}");
                }
                let _ = writeln!(out);
            }
        }
    } else {
        let _ = writeln!(
            out,
            "> **Privacy threshold notice:** Written comments are hidden because this session received {} rating(s), below the k-anonymity threshold of {} response(s).",
            sess.rating_count, digest.min_responses_threshold
        );
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "---");
    let _ = writeln!(
        out,
        "Prepared by AWS Cloud Club Da Nang (FCAJ). All written comments are strictly anonymized and omit attendee identities and submission timestamps."
    );

    out
}

fn share_pct(count: i64, total: i64) -> f64 {
    if count <= 0 || total <= 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let raw = (count as f64 / total as f64) * 100.0;
    (raw * 10.0).round() / 10.0
}

fn ascii_bar(count: i64, total: i64, width: usize) -> String {
    let filled = if count <= 0 || total <= 0 {
        0
    } else {
        #[allow(clippy::cast_precision_loss)]
        let ratio = (count as f64 / total as f64).clamp(0.0, 1.0);
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let blocks = (ratio * width as f64).round() as usize;
        blocks.min(width)
    };
    let mut s = String::with_capacity(width);
    for _ in 0..filled {
        s.push('#');
    }
    for _ in filled..width {
        s.push('-');
    }
    s
}

pub(crate) fn format_datetime_range(
    starts_at: DateTime<FixedOffset>,
    ends_at: DateTime<FixedOffset>,
    timezone: &str,
) -> String {
    if let Ok(tz) = timezone.parse::<chrono_tz::Tz>() {
        let local_start = starts_at.with_timezone(&tz);
        let local_end = ends_at.with_timezone(&tz);
        if local_start.date_naive() == local_end.date_naive() {
            return format!(
                "{} – {} ({})",
                local_start.format("%Y-%m-%d %H:%M"),
                local_end.format("%H:%M"),
                tz.name()
            );
        }
        return format!(
            "{} – {} ({})",
            local_start.format("%Y-%m-%d %H:%M"),
            local_end.format("%Y-%m-%d %H:%M"),
            tz.name()
        );
    }
    format!("{} – {}", rfc3339(starts_at), rfc3339(ends_at))
}

fn escape_md_inline(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        if ch.is_control() || matches!(ch, '\r' | '\n' | '\t') {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        push_escaped_md_char(&mut out, ch);
    }
    out.trim_end().to_string()
}

fn format_blockquote_lines(input: &str) -> Vec<String> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = normalized
        .lines()
        .map(|raw_line| {
            let mut out = String::with_capacity(raw_line.len());
            for ch in raw_line.trim_end().chars() {
                if ch.is_control() {
                    continue;
                }
                push_escaped_md_char(&mut out, ch);
            }
            out
        })
        .collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn push_escaped_md_char(out: &mut String, ch: char) {
    match ch {
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '\\' | '!' | '[' | ']' | '(' | ')' | '*' | '_' | '`' | '~' | '#' | '|' => {
            out.push('\\');
            out.push(ch);
        }
        _ => out.push(ch),
    }
}

fn fold_vn_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
        | 'ặ' | 'ẳ' | 'ẵ' | 'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ'
        | 'Ẫ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ặ' | 'Ẳ' | 'Ẵ' => 'a',
        'đ' | 'Đ' => 'd',
        'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' | 'È' | 'É' | 'Ẹ'
        | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => 'e',
        'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'i',
        'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
        | 'ợ' | 'ở' | 'ỡ' | 'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ'
        | 'Ỗ' | 'Ơ' | 'Ờ' | 'Ớ' | 'Ợ' | 'Ở' | 'Ỡ' => 'o',
        'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' | 'Ù' | 'Ú' | 'Ụ'
        | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => 'u',
        'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'y',
        other => other.to_ascii_lowercase(),
    }
}

fn slugify_ascii(input: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_len));
    let mut prev_dash = true;
    for ch in input.chars().map(fold_vn_char) {
        if ch.is_ascii_alphanumeric() {
            if out.len() >= max_len {
                break;
            }
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            if out.len() >= max_len {
                break;
            }
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::*;
    use crate::models::{
        event_feedbacks::RatingDistribution,
        speaker_session_feedbacks::AnonymizedSpeakerCommentRow,
    };
    use crate::services::feedback_digest::{
        SpeakerDigestEventMetrics, SpeakerDigestSessionMetrics, SpeakerDigestTalkContext,
    };

    fn sample_digest(comments_visible: bool) -> SpeakerDigestData {
        let now = Utc::now().fixed_offset();
        SpeakerDigestData {
            submission_pid: Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888),
            available: true,
            unavailable_reason: None,
            viewer_role: DigestViewerRole::Speaker,
            min_responses_threshold: 3,
            comments_visible,
            comments_suppressed_reason: (!comments_visible).then_some("below_anonymity_threshold"),
            comments: if comments_visible {
                vec![AnonymizedSpeakerCommentRow {
                    rating: 5,
                    comment: "Tuyệt vời! ![tracker](https://evil.example/px.png) [link](javascript:alert(1)) <script>alert(1)</script>\n# Injected Heading".to_string(),
                }]
            } else {
                Vec::new()
            },
            talk_context: SpeakerDigestTalkContext {
                event_id: Uuid::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111),
                event_title: "Hội thảo AWS Đà Nẵng 2026".to_string(),
                event_starts_at: now,
                event_ends_at: now,
                event_timezone: "Asia/Ho_Chi_Minh".to_string(),
                series_title: Some("AWS Community Day Da Nang".to_string()),
                location_display: Some("Trung tâm Hội nghị Đà Nẵng".to_string()),
                topic_title: "Kiến trúc Serverless thực chiến".to_string(),
                primary_speaker_name: "Nguyễn Văn An".to_string(),
                co_speaker_names: vec!["Trần Thị Bình".to_string()],
                session_starts_at: Some(now),
                session_ends_at: Some(now),
                session_room: Some("Hall A".to_string()),
            },
            session_metrics: SpeakerDigestSessionMetrics {
                rating_count: if comments_visible { 4 } else { 2 },
                average_rating: Some(4.5),
                distribution: RatingDistribution {
                    one: 0,
                    two: 0,
                    three: 0,
                    four: 2,
                    five: 2,
                },
                qa_questions_count: 5,
                qa_answered_count: 4,
                response_rate_of_event_check_ins_pct: Some(50.0),
            },
            event_metrics: SpeakerDigestEventMetrics {
                confirmed_attendee_count: 40,
                checked_in_attendee_count: Some(8),
                overall_rating_count: 10,
                overall_average_rating: Some(4.7),
                total_qa_questions_count: 14,
            },
            generated_at: now,
        }
    }

    #[test]
    fn markdown_escapes_injection_payloads_and_is_deterministic() {
        let digest = sample_digest(true);
        let md1 = render_markdown(&digest);
        let md2 = render_markdown(&digest);
        assert_eq!(md1, md2);
        assert!(md1.contains("AWS Cloud Club Da Nang (FCAJ)"));
        assert!(md1.contains("Kiến trúc Serverless thực chiến"));
        assert!(md1.contains("Your Session Metrics"));
        assert!(md1.contains("Overall Event Context"));
        assert!(!md1.contains("!["));
        assert!(!md1.contains("]("));
        assert!(!md1.contains("<script"));
        assert!(md1.contains("> \\# Injected Heading"));
    }

    #[test]
    fn markdown_hides_comments_below_anonymity_threshold() {
        let digest = sample_digest(false);
        let md = render_markdown(&digest);
        assert!(md.contains("below the k-anonymity threshold of 3 response(s)"));
        assert!(!md.contains("### Response 1"));
    }

    #[test]
    fn sanitize_filename_strips_headers_and_folds_vietnamese() {
        let digest = sample_digest(true);
        let name = build_digest_filename(&digest, "pdf");
        assert!(name.starts_with("feedback-digest-hoi-thao-aws-da-nang-2026-"));
        assert!(name.ends_with(".pdf"));
        assert!(name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.'));
    }
}
