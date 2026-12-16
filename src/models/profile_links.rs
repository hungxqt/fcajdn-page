//! Structural validation and canonical storage for applicant profile links.
use std::sync::LazyLock;

use regex::Regex;
use reqwest::Url;

pub const PROFILE_LINK_MAX_LENGTH: usize = 512;

const LINKEDIN_HOSTS: &[&str] = &[
    "linkedin.com",
    "www.linkedin.com",
    "vn.linkedin.com",
    "sg.linkedin.com",
    "uk.linkedin.com",
];
const FACEBOOK_HOSTS: &[&str] = &["facebook.com", "www.facebook.com", "m.facebook.com"];
const FACEBOOK_ROUTES: &[&str] = &[
    "about",
    "ads",
    "business",
    "checkpoint",
    "community",
    "dialog",
    "directory",
    "events",
    "feed",
    "friends",
    "gaming",
    "groups",
    "help",
    "home",
    "login",
    "logout",
    "marketplace",
    "me",
    "memories",
    "messages",
    "notifications",
    "pages",
    "people",
    "permalink",
    "photo",
    "photos",
    "plugins",
    "policies",
    "privacy",
    "profile",
    "public",
    "recover",
    "reel",
    "reels",
    "saved",
    "search",
    "settings",
    "share",
    "sharer",
    "stories",
    "story",
    "terms",
    "videos",
    "watch",
];
static LINKEDIN_SLUG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[\p{L}\p{N}-]*[\p{L}\p{N}][\p{L}\p{N}-]*\z").unwrap());

#[derive(Clone, Copy)]
pub enum ProfilePlatform {
    LinkedIn,
    Facebook,
}

#[derive(Debug, Clone, Copy)]
pub enum ProfileLinkError {
    InvalidUrl,
    TooLong,
}

impl ProfileLinkError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidUrl => "invalid_url",
            Self::TooLong => "too_long",
        }
    }
}

fn decode_component(raw: &str) -> Option<String> {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let mut input = raw.bytes();
    let mut decoded = Vec::with_capacity(raw.len());
    while let Some(byte) = input.next() {
        decoded.push(if byte == b'%' {
            hex(input.next()?)? * 16 + hex(input.next()?)?
        } else {
            byte
        });
    }
    String::from_utf8(decoded).ok()
}

fn facebook_username(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        && !lower.ends_with(".php")
        && !FACEBOOK_ROUTES.contains(&lower.as_str())
}

fn query_id(query: Option<&str>, profile_php: bool) -> Result<Option<String>, ProfileLinkError> {
    use ProfileLinkError::InvalidUrl;

    let mut id = None;
    for parameter in query
        .filter(|q| !q.is_empty())
        .into_iter()
        .flat_map(|q| q.split('&'))
    {
        let (key, value) = parameter.split_once('=').unwrap_or((parameter, ""));
        let key = decode_component(key).ok_or(InvalidUrl)?;
        let value = decode_component(value).ok_or(InvalidUrl)?;
        let tracking = key.to_ascii_lowercase();
        if tracking.starts_with("utm_")
            || matches!(tracking.as_str(), "trk" | "fbclid" | "mibextid")
        {
            continue;
        }
        if !profile_php
            || key != "id"
            || id.is_some()
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || !value.bytes().any(|byte| byte != b'0')
        {
            return Err(InvalidUrl);
        }
        id = Some(value);
    }
    if profile_php && id.is_none() {
        return Err(InvalidUrl);
    }
    Ok(id)
}

impl ProfilePlatform {
    pub const fn field(self) -> &'static str {
        match self {
            Self::LinkedIn => "linkedin_url",
            Self::Facebook => "facebook_url",
        }
    }

    pub const fn invalid_message(self) -> &'static str {
        match self {
            Self::LinkedIn => "Enter a personal LinkedIn URL such as https://www.linkedin.com/in/your-name.",
            Self::Facebook => "Enter a personal Facebook URL such as https://www.facebook.com/your.name or a profile.php?id= link.",
        }
    }

    /// Empty input clears the value. All other input must describe a supported HTTPS profile.
    ///
    /// # Errors
    ///
    /// The raw or canonical URL is too long, or the raw URL has an unsupported structure.
    pub fn normalize(self, input: &str) -> Result<Option<String>, ProfileLinkError> {
        use ProfileLinkError::{InvalidUrl, TooLong};

        if input.chars().any(char::is_control) {
            return Err(InvalidUrl);
        }
        let input = input.trim();
        if input.is_empty() {
            return Ok(None);
        }
        if input.chars().count() > PROFILE_LINK_MAX_LENGTH {
            return Err(TooLong);
        }
        if input.contains('\\') || input.chars().any(char::is_whitespace) {
            return Err(InvalidUrl);
        }
        let (scheme, rest) = input.split_once("://").ok_or(InvalidUrl)?;
        if !scheme.eq_ignore_ascii_case("https") {
            return Err(InvalidUrl);
        }
        let end_authority = rest.find(['/', '?', '#']).ok_or(InvalidUrl)?;
        let (authority, tail) = rest.split_at(end_authority);
        let (raw_host, port) = authority.split_once(':').unwrap_or((authority, "443"));
        let (hosts, host) = match self {
            Self::LinkedIn => (LINKEDIN_HOSTS, "www.linkedin.com"),
            Self::Facebook => (FACEBOOK_HOSTS, "www.facebook.com"),
        };
        if !hosts.iter().any(|host| raw_host.eq_ignore_ascii_case(host))
            || port.trim_start_matches('0') != "443"
        {
            return Err(InvalidUrl);
        }
        let parsed = Url::parse(input).map_err(|_| InvalidUrl)?;
        if parsed.host_str() != Some(raw_host.to_ascii_lowercase().as_str()) {
            return Err(InvalidUrl);
        }

        // Inspect the original path so dot segments cannot disappear in the URL parser.
        let without_fragment = tail.split_once('#').map_or(tail, |(path, _)| path);
        let (path, query) = without_fragment
            .split_once('?')
            .map_or((without_fragment, None), |(path, query)| {
                (path, Some(query))
            });
        let path = path.strip_prefix('/').ok_or(InvalidUrl)?;
        let path = path.strip_suffix('/').unwrap_or(path);
        let segments: Vec<String> = path
            .split('/')
            .map(decode_component)
            .collect::<Option<_>>()
            .ok_or(InvalidUrl)?;

        let mut canonical = Url::parse(&format!("https://{host}")).map_err(|_| InvalidUrl)?;
        let profile_php = match (self, segments.as_slice()) {
            (Self::LinkedIn, [section, slug])
                if section == "in" && LINKEDIN_SLUG.is_match(slug) =>
            {
                false
            }
            (Self::Facebook, [name]) if name == "profile.php" => true,
            (Self::Facebook, [name]) if facebook_username(name) => false,
            _ => return Err(InvalidUrl),
        };
        canonical
            .path_segments_mut()
            .map_err(|()| InvalidUrl)?
            .extend(&segments);
        if let Some(id) = query_id(query, profile_php)? {
            canonical.query_pairs_mut().append_pair("id", &id);
        }
        let result: String = canonical.into();
        if result.chars().count() > PROFILE_LINK_MAX_LENGTH {
            return Err(TooLong);
        }
        Ok(Some(result))
    }

    /// Canonical href for current or legacy stored values.
    #[must_use]
    pub fn href(self, stored: Option<&str>) -> Option<String> {
        self.normalize(stored?).ok().flatten()
    }

    /// Provide a safe href and flag a malformed stored value for reviewers.
    #[must_use]
    pub fn for_review(self, stored: Option<&str>) -> (Option<String>, Option<bool>) {
        match stored.map(|value| self.normalize(value)).transpose() {
            Ok(href) => (href.flatten(), None),
            Err(_) => (None, Some(true)),
        }
    }

    pub fn validate(self, value: &str) -> Result<(), validator::ValidationError> {
        self.normalize(value).map(|_| ()).map_err(|error| {
            let mut violation = validator::ValidationError::new(error.code());
            violation.message = Some(
                match error {
                    ProfileLinkError::InvalidUrl => self.invalid_message(),
                    ProfileLinkError::TooLong => "The link must not exceed 512 characters.",
                }
                .into(),
            );
            violation
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Example {
        platform: String,
        input: String,
        expected: String,
    }

    #[test]
    fn shared_profile_link_examples() {
        let cases: Vec<Example> = serde_json::from_str(include_str!(
            "../../frontend/src/lib/__tests__/profileLinks.fixtures.json"
        ))
        .unwrap();
        for case in cases {
            let platform = match case.platform.as_str() {
                "linkedin" => ProfilePlatform::LinkedIn,
                "facebook" => ProfilePlatform::Facebook,
                other => panic!("unknown platform: {other}"),
            };
            match platform.normalize(&case.input) {
                Ok(Some(url)) => {
                    assert_eq!(url, case.expected, "{:?}", case.input);
                    assert_eq!(
                        platform.normalize(&url).unwrap().as_deref(),
                        Some(url.as_str())
                    );
                }
                Ok(None) => assert_eq!(case.expected, "required", "{:?}", case.input),
                Err(error) => assert_eq!(error.code(), case.expected, "{:?}", case.input),
            }
        }
    }
}
