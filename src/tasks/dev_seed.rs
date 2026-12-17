use loco_rs::prelude::*;
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseTransaction, DbBackend, IsolationLevel, Statement,
    TransactionTrait,
};

use super::dev_seed_app::settings::{normalize_origin, AppSettings};

pub(super) const DEV_ORIGIN: &str = "https://dev-page.awsfcaj.tech";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    DryRun,
    Apply,
    Verify,
}

impl Mode {
    pub(super) fn parse(vars: &task::Vars) -> Result<Self> {
        let mut dry_run = None;
        let mut verify = false;
        let mut confirm = false;
        for arg in vars.args() {
            match arg.as_str() {
                "dry_run:true" if dry_run.is_none() => dry_run = Some(true),
                "dry_run:false" if dry_run.is_none() => dry_run = Some(false),
                "verify_only:true" if !verify => verify = true,
                "confirm:dev-page" if !confirm => confirm = true,
                _ => {
                    return Err(Error::string(
                        "Dev seed guard refused: invalid or duplicate arguments",
                    ))
                }
            }
        }
        match (dry_run, verify, confirm) {
            (None | Some(true), false, false) => Ok(Self::DryRun),
            (None | Some(true), true, false) => Ok(Self::Verify),
            (Some(false), false, true) => Ok(Self::Apply),
            _ => Err(Error::string(
                "Dev seed guard refused: conflicting arguments or missing apply confirmation",
            )),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::DryRun => "dry_run",
            Self::Apply => "apply",
            Self::Verify => "verify_only",
        }
    }
}

pub(super) fn check_marker(marker: Option<&str>) -> Result<()> {
    if marker != Some("true") {
        return Err(Error::string(
            "Dev seed guard refused: Dev Compose marker must be true",
        ));
    }
    Ok(())
}

pub(super) fn check_origins(host: &str, frontend: &str) -> Result<()> {
    for (value, label) in [(host, "HOST"), (frontend, "FRONTEND_URL")] {
        let origin = value.trim();
        let without_default_port = origin.strip_suffix(":443").unwrap_or(origin);
        if !without_default_port.eq_ignore_ascii_case(DEV_ORIGIN)
            || normalize_origin(origin).as_deref() != Some(DEV_ORIGIN)
        {
            return Err(Error::string(&format!(
                "Dev seed guard refused: effective {label} must match the Dev origin"
            )));
        }
    }
    Ok(())
}

pub(super) async fn check_database(tx: &DatabaseTransaction) -> Result<()> {
    let row = tx
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT current_database()::text AS database_name",
        ))
        .await
        .map_err(|_| {
            Error::string("Dev seed guard refused: could not identify the connected database")
        })?;
    let name = row.and_then(|row| row.try_get::<String>("", "database_name").ok());
    check_database_name(name.as_deref())
}

fn check_database_name(name: Option<&str>) -> Result<()> {
    if name != Some("event_platform_dev") {
        return Err(Error::string(
            "Dev seed guard refused: connected database must be event_platform_dev",
        ));
    }
    Ok(())
}

/// Require an explicit Compose opt-in and verify the connected database inside
/// the same transaction that will inspect or install the fixture.
pub(super) async fn begin(
    ctx: &AppContext,
    vars: &task::Vars,
    marker_name: &'static str,
) -> Result<(Mode, DatabaseTransaction)> {
    let mode = Mode::parse(vars)?;
    let marker = std::env::var(marker_name).ok();
    check_marker(marker.as_deref())?;
    let settings = AppSettings::get(ctx).map_err(|_| {
        Error::string("Dev seed guard refused: could not read effective frontend origin")
    })?;
    check_origins(&ctx.config.server.host, &settings.frontend_url)?;

    let access_mode = if mode == Mode::Apply {
        AccessMode::ReadWrite
    } else {
        AccessMode::ReadOnly
    };
    // Apply uses READ COMMITTED: after waiting for the transaction lock, the next
    // statement must see the previous installer commit. Verify uses one snapshot.
    let isolation = if mode == Mode::Apply {
        IsolationLevel::ReadCommitted
    } else {
        IsolationLevel::RepeatableRead
    };
    let tx = ctx
        .db
        .begin_with_config(Some(isolation), Some(access_mode))
        .await
        .map_err(|_| Error::string("Dev seed could not start a database transaction"))?;
    check_database(&tx).await?;
    Ok((mode, tx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_and_confirmation_are_exact() {
        let parse = |args: &[&str]| {
            Mode::parse(&task::Vars::from_args(
                args.iter().map(ToString::to_string).collect(),
            ))
        };
        assert_eq!(parse(&[]).unwrap(), Mode::DryRun);
        assert_eq!(parse(&["dry_run:true"]).unwrap(), Mode::DryRun);
        assert_eq!(parse(&["verify_only:true"]).unwrap(), Mode::Verify);
        assert_eq!(
            parse(&["dry_run:false", "confirm:dev-page"]).unwrap(),
            Mode::Apply
        );
        for args in [
            &["dry_run:false"][..],
            &["verify_only:false"],
            &["dry_run:FALSE"],
            &["dry_run:false", "confirm:production"],
            &["dry_run:true", "confirm:dev-page"],
            &["dry_run:false", "verify_only:true", "confirm:dev-page"],
            &["dry_run:true", "dry_run:true"],
            &["--force"],
            &["marker:true"],
            &["database:event_platform_dev"],
            &["HOST:https://dev-page.awsfcaj.tech"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn dev_identity_is_required_independently_of_loco_environment() {
        for marker in [None, Some("false"), Some("TRUE"), Some("yes")] {
            assert!(check_marker(marker).is_err());
        }
        check_marker(Some("true")).unwrap();
        check_origins(DEV_ORIGIN, "https://DEV-PAGE.AWSFCAJ.TECH:443").unwrap();
        check_database_name(Some("event_platform_dev")).unwrap();
        for origin in [
            "",
            "https://page.awsfcaj.tech",
            "https://dev-page.awsfcaj.tech.example.test",
            "http://dev-page.awsfcaj.tech",
            "https://dev-page.awsfcaj.tech:444",
            "https://[dev-page.awsfcaj.tech]",
            "https://dev-page.awsfcaj.tech/path",
            "https://dev-page.awsfcaj.tech@other.example.test",
        ] {
            assert!(check_origins(origin, DEV_ORIGIN).is_err());
            assert!(check_origins(DEV_ORIGIN, origin).is_err());
        }
        for database in [
            None,
            Some("event_platform"),
            Some("event_platform_test"),
            Some("event_platform_dev_copy"),
        ] {
            assert!(check_database_name(database).is_err());
        }
    }
}
