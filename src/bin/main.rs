use std::path::Path;

use event_platform::app::App;
use loco_rs::cli;
use migration::Migrator;

fn main() -> loco_rs::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if is_development_env(&args) {
        load_dotenv_if_present(Path::new(".env"));
    }

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| loco_rs::Error::Message(format!("failed to build tokio runtime: {err}")))?
        .block_on(cli::main::<App, Migrator>())
}

/// Returns true when the effective Loco environment is `development`.
fn is_development_env(args: &[String]) -> bool {
    if let Some(env_arg) = requested_environment_from_args(args) {
        return env_arg == "development";
    }
    std::env::var("LOCO_ENV")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .is_none_or(|v| v == "development")
}

/// Extracts `-e <env>` / `--environment <env>` (or `=...`) from CLI arguments.
fn requested_environment_from_args(args: &[String]) -> Option<&str> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(val) = arg
            .strip_prefix("--environment=")
            .or_else(|| arg.strip_prefix("-e="))
        {
            return Some(val);
        }
        if arg == "--environment" || arg == "-e" {
            return iter.next().map(String::as_str);
        }
    }
    None
}

/// Loads variables from `path` into the process environment without overwriting existing values.
fn load_dotenv_if_present(path: &Path) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return;
    };
    for line in contents.lines() {
        if let Some((key, value)) = parse_env_line(line) {
            if std::env::var_os(&key).is_none() {
                std::env::set_var(key, value);
            }
        }
    }
}

/// Parses one `.env` assignment (`KEY=VALUE`), ignoring comments and blank lines.
fn parse_env_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let body = trimmed
        .strip_prefix("export ")
        .map(str::trim_start)
        .unwrap_or(trimmed);
    let (raw_key, raw_val) = body.split_once('=')?;
    let key = raw_key.trim();
    if !is_valid_env_key(key) {
        return None;
    }
    let val = parse_env_value(raw_val.trim());
    Some((key.to_string(), val))
}

fn is_valid_env_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
}

fn parse_env_value(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        return raw[1..raw.len() - 1].to_string();
    }
    // Strip inline `# comment` only when preceded by whitespace so `#` inside values stays intact.
    let bytes = raw.as_bytes();
    for (idx, window) in bytes.windows(2).enumerate() {
        if window[0].is_ascii_whitespace() && window[1] == b'#' {
            return raw[..idx].trim_end().to_string();
        }
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dotenv_lines_and_comments() {
        assert_eq!(parse_env_line(""), None);
        assert_eq!(parse_env_line("  # a comment"), None);
        assert_eq!(
            parse_env_line("MAILER_HOST=smtp-relay.brevo.com # relay"),
            Some((
                "MAILER_HOST".to_string(),
                "smtp-relay.brevo.com".to_string()
            ))
        );
        assert_eq!(
            parse_env_line("export MAIL_FROM='Event Platform <tqhung0105@gmail.com>'"),
            Some((
                "MAIL_FROM".to_string(),
                "Event Platform <tqhung0105@gmail.com>".to_string()
            ))
        );
        assert_eq!(
            parse_env_line("MAILER_PASSWORD=\"abc#123\""),
            Some(("MAILER_PASSWORD".to_string(), "abc#123".to_string()))
        );
    }

    #[test]
    fn reads_environment_flag_variants() {
        let s = |items: &[&str]| items.iter().map(|v| (*v).to_string()).collect::<Vec<_>>();
        assert_eq!(
            requested_environment_from_args(&s(&["start", "-e", "production"])),
            Some("production")
        );
        assert_eq!(
            requested_environment_from_args(&s(&["doctor", "--environment=test"])),
            Some("test")
        );
        assert_eq!(
            requested_environment_from_args(&s(&["start", "--all"])),
            None
        );
    }
}
