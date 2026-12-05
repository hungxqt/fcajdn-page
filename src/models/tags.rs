//! Shared canonical topic/interest tag normalizer (`P2-F02-T02`, reused in Phase 4).

use crate::errors::AppError;

pub const MIN_TAG_LENGTH: usize = 2;
pub const MAX_TAG_LENGTH: usize = 50;
pub const MAX_PROFILE_TECHNICAL_INTERESTS: usize = 8;
pub const MAX_DIRECTORY_FOCUS_TAGS: usize = 8;

/// Curated AWS and cloud community tags exposed via `GET /api/v1/tags/suggestions`.
/// Every slug is strictly valid under [`normalize_topic_tag`].
pub const CANONICAL_AWS_FOCUS_TAGS: &[(&str, &str)] = &[
    ("aws-serverless", "AWS Serverless"),
    ("containers-eks", "Containers & EKS"),
    ("ai-ml-bedrock", "AI / ML & Bedrock"),
    ("cloud-security", "Cloud Security & IAM"),
    ("devops-cicd", "DevOps & CI/CD"),
    ("iac-cdk-terraform", "IaC (CDK / Terraform)"),
    ("databases", "Databases & Storage"),
    ("data-analytics", "Data & Analytics"),
    ("networking-vpc", "Networking & VPC"),
    ("observability", "Observability & FinOps"),
    ("rust-backend", "Rust & Backend"),
    ("frontend-web", "Frontend & Web"),
    ("system-architecture", "System Architecture"),
    ("aws-community", "AWS Community"),
    ("certifications-career", "Certifications & Career"),
    ("open-source", "Open Source"),
];

/// Canonicalize a single topic/interest tag to lowercase ASCII kebab-case (`^[a-z0-9][a-z0-9-]{0,48}[a-z0-9]$`).
///
/// - Trims leading/trailing whitespace; returns `Ok(None)` when empty/whitespace-only.
/// - Rejects control characters, non-ASCII characters, punctuation, or leading/trailing `-`/`_`.
/// - Converts internal spaces and underscores to `-`, collapses repeated `-`, and enforces length `2..=50`.
pub fn normalize_topic_tag(raw: &str) -> Result<Option<String>, AppError> {
    normalize_topic_tag_for_field(raw, "tags")
}

/// Same normalization as [`normalize_topic_tag`], attributing validation errors to `field`.
pub fn normalize_topic_tag_for_field(raw: &str, field: &str) -> Result<Option<String>, AppError> {
    if raw.chars().any(char::is_control) {
        return Err(AppError::validation(
            field,
            "invalid_tag",
            "Tags must not contain line breaks or control characters.",
        ));
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let mut slug = String::with_capacity(trimmed.len());
    let mut prev_hyphen = false;
    for ch in trimmed.chars() {
        if matches!(ch, ' ' | '_' | '-') {
            if !slug.is_empty() && !prev_hyphen {
                slug.push('-');
                prev_hyphen = true;
            } else if slug.is_empty() {
                return Err(AppError::validation(
                    field,
                    "invalid_tag",
                    "Tags must start and end with a letter or number.",
                ));
            }
        } else if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else {
            return Err(AppError::validation(
                field,
                "invalid_tag",
                "Tags may only contain ASCII letters, numbers, spaces, underscores, or hyphens.",
            ));
        }
    }

    if prev_hyphen || slug.is_empty() {
        return Err(AppError::validation(
            field,
            "invalid_tag",
            "Tags must start and end with a letter or number.",
        ));
    }

    if !(MIN_TAG_LENGTH..=MAX_TAG_LENGTH).contains(&slug.len()) {
        return Err(AppError::validation(
            field,
            "invalid_tag_length",
            "Each tag must be between 2 and 50 characters.",
        ));
    }

    Ok(Some(slug))
}

/// Normalize, deduplicate (preserving first-seen order), and bound a list of topic/interest tags.
pub fn normalize_tag_list(raw: Vec<String>, max_items: usize) -> Result<Vec<String>, AppError> {
    normalize_tag_list_for_field(raw, max_items, "tags")
}

/// Same as [`normalize_tag_list`], attributing validation errors to `field`.
pub fn normalize_tag_list_for_field(
    raw: Vec<String>,
    max_items: usize,
    field: &str,
) -> Result<Vec<String>, AppError> {
    if raw.len() > max_items.saturating_mul(4).max(32) {
        return Err(AppError::validation(
            field,
            "too_many_tags",
            &format!("You can specify at most {max_items} tags."),
        ));
    }

    let mut normalized = Vec::with_capacity(raw.len().min(max_items));
    for entry in raw {
        if let Some(tag) = normalize_topic_tag_for_field(&entry, field)? {
            if !normalized.contains(&tag) {
                normalized.push(tag);
                if normalized.len() > max_items {
                    return Err(AppError::validation(
                        field,
                        "too_many_tags",
                        &format!("You can specify at most {max_items} tags."),
                    ));
                }
            }
        }
    }

    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_tags_are_all_already_normalized() {
        for (slug, label) in CANONICAL_AWS_FOCUS_TAGS {
            assert!(!label.trim().is_empty());
            let parsed = normalize_topic_tag(slug).expect("valid canonical slug");
            assert_eq!(parsed.as_deref(), Some(*slug), "slug {slug} changed");
        }
    }

    #[test]
    fn normalizes_whitespace_case_and_separators() {
        assert_eq!(normalize_topic_tag("   ").unwrap(), None);
        assert_eq!(
            normalize_topic_tag("  AWS_Serverless  ")
                .unwrap()
                .as_deref(),
            Some("aws-serverless")
        );
        assert_eq!(
            normalize_topic_tag("AI   ML---Bedrock").unwrap().as_deref(),
            Some("ai-ml-bedrock")
        );
    }

    #[test]
    fn rejects_invalid_characters_controls_and_bounds() {
        assert!(normalize_topic_tag("a").is_err());
        assert!(normalize_topic_tag(&"a".repeat(51)).is_err());
        assert!(normalize_topic_tag("aws\nlambda").is_err());
        assert!(normalize_topic_tag("-leading").is_err());
        assert!(normalize_topic_tag("trailing-").is_err());
        assert!(normalize_topic_tag("c++").is_err());
        assert!(normalize_topic_tag("điện-toán").is_err());
    }

    #[test]
    fn deduplicates_preserving_first_seen_order_and_enforces_max_count() {
        let out = normalize_tag_list(
            vec![
                "  AWS Serverless ".to_string(),
                "".to_string(),
                "rust_backend".to_string(),
                "aws-serverless".to_string(),
                "Containers EKS".to_string(),
            ],
            8,
        )
        .unwrap();
        assert_eq!(
            out,
            vec!["aws-serverless", "rust-backend", "containers-eks"]
        );

        let too_many: Vec<String> = (0..=8).map(|i| format!("tag-{i:02}")).collect();
        let err = normalize_tag_list_for_field(too_many, 8, "focus_tags").unwrap_err();
        assert!(matches!(err, AppError::ValidationFailed(_)));
    }
}
