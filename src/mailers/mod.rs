use std::sync::OnceLock;

use include_dir::Dir;
use tera::Tera;

use crate::errors::AppError;

pub mod auth;
pub mod event_notifications;

struct EmbeddedTemplates {
    dir: Dir<'static>,
    parsed: OnceLock<Result<Tera, String>>,
}

impl EmbeddedTemplates {
    const fn new(dir: Dir<'static>) -> Self {
        Self {
            dir,
            parsed: OnceLock::new(),
        }
    }

    fn get(&self) -> Result<&Tera, AppError> {
        self.parsed
            .get_or_init(|| load_templates(&self.dir))
            .as_ref()
            .map_err(|message| AppError::Internal(message.clone()))
    }
}

fn load_templates(dir: &Dir<'_>) -> Result<Tera, String> {
    let mut tera = Tera::default();
    for file in dir.files() {
        let name = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "invalid mail template path".to_string())?;
        let content = std::str::from_utf8(file.contents())
            .map_err(|e| format!("mail template {name} is not UTF-8: {e}"))?;
        tera.add_raw_template(name, content)
            .map_err(|e| format!("mail template {name}: {e}"))?;
    }
    Ok(tera)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_templates_reuse_the_compiled_tera_instance() {
        static TEMPLATES: EmbeddedTemplates = EmbeddedTemplates::new(include_dir::include_dir!(
            "$CARGO_MANIFEST_DIR/src/mailers/auth/welcome"
        ));
        let first = TEMPLATES.get().unwrap();
        assert!(std::ptr::eq(first, TEMPLATES.get().unwrap()));
        assert!(first.contains_template("html.t"));
    }
}
