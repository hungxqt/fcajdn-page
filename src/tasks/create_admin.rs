use loco_rs::prelude::*;

use crate::services::identity;

/// Operator-only way to grant the `admin` role (design 7.9). There is no API for it.
pub struct CreateAdmin;

#[async_trait]
impl Task for CreateAdmin {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "create_admin".to_string(),
            detail: "Grant the admin role to an existing user.\nUsage:\ncargo loco task create_admin email:user@example.com".to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let email = vars
            .cli_arg("email")
            .map_err(|_| Error::string("email is mandatory"))?;

        let user = identity::grant_admin(app_context, email)
            .await
            .map_err(|err| Error::string(&format!("could not grant admin: {err}")))?;

        tracing::info!(user_pid = %user.pid, "admin role granted");
        println!("Admin role granted to user {}", user.pid);
        Ok(())
    }
}
