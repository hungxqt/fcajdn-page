//! Operator CLI for contribution capabilities (ADR-057, design 3.5, 4.8).
//!
//! `cargo loco task contribution_access action:grant email:<admin e-mail>
//! capability:contributions.manage reason:"..."`; `action:revoke` takes the same vars, and
//! `action:list` prints the active grants. No in-app endpoint can grant a capability.

use loco_rs::prelude::*;

use crate::services::{
    begin_locking_tx,
    contributions::access::{self, Capability, GrantOutcome},
};

const ACTIONS: &str = "grant, revoke, list";

pub struct ContributionAccess;

fn required<'a>(vars: &'a task::Vars, key: &str) -> Result<&'a str> {
    vars.cli_arg(key)
        .map_err(|_| Error::string(&format!("{key} is required")))
}

fn capability(vars: &task::Vars) -> Result<Capability> {
    let raw = required(vars, "capability")?;
    Capability::parse(raw.trim()).ok_or_else(|| {
        let accepted: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
        Error::string(&format!(
            "unknown capability {raw}; accepted values: {}",
            accepted.join(", ")
        ))
    })
}

#[async_trait]
impl Task for ContributionAccess {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "contribution_access".to_string(),
            detail: "Grant, revoke or list contribution capabilities of admins.\nUsage:\n\
                     cargo loco task contribution_access action:grant email:admin@example.com \
                     capability:contributions.manage reason:\"...\"\n\
                     cargo loco task contribution_access action:revoke email:... capability:... reason:\"...\"\n\
                     cargo loco task contribution_access action:list"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let action = required(vars, "action")?.trim().to_string();
        match action.as_str() {
            "list" => {
                let rows = access::list(&app_context.db).await?;
                if rows.is_empty() {
                    println!("No active contribution capability grants.");
                }
                for row in rows {
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        row.user_pid,
                        row.user_email,
                        row.capability,
                        row.granted_at.to_rfc3339(),
                        row.grant_reason
                    );
                }
                Ok(())
            }
            "grant" | "revoke" => {
                let email = required(vars, "email")?;
                let capability = capability(vars)?;
                let reason = required(vars, "reason")?;
                let tx = begin_locking_tx(&app_context.db)
                    .await
                    .map_err(|e| Error::string(&e.to_string()))?;
                let result = if action == "grant" {
                    access::grant(&tx, email, capability, reason).await
                } else {
                    access::revoke(&tx, email, capability, reason).await
                };
                let (outcome, user_pid) = match result {
                    Ok(done) => done,
                    Err(err) => {
                        tracing::warn!(
                            task = "contribution_access",
                            action = action.as_str(),
                            capability = capability.as_str(),
                            error = %err,
                            "contribution access change refused"
                        );
                        return Err(Error::string(&format!("could not {action}: {err}")));
                    }
                };
                tx.commit().await?;
                let message = match outcome {
                    GrantOutcome::Granted => "granted",
                    GrantOutcome::AlreadyGranted => "already granted (no change)",
                    GrantOutcome::Revoked => "revoked",
                    GrantOutcome::NotGranted => "not granted (no change)",
                };
                println!("{capability} {message} for user {user_pid}");
                Ok(())
            }
            other => Err(Error::string(&format!(
                "unknown action {other}; accepted values: {ACTIONS}"
            ))),
        }
    }
}
