//! Steps 7 and 8: what the user sees after typing the password.

use octopus_core::config::fill;

use super::{Context, StepError};
use crate::runner::Cmd;

/// Its packages are already there; this writes its files. Everything goes
/// through the user, who may have links anywhere in the home folder.
pub fn component(ctx: &Context, id: &str) -> Result<(), StepError> {
    let component = ctx.catalog.component(id);
    let component = component.ok_or_else(|| StepError::Unexpected(format!("no component {id}")))?;
    for file in &component.files {
        let template = ctx.catalog.file(&file.source);
        let template =
            template.ok_or_else(|| StepError::Unexpected(format!("{} is missing", file.source)))?;
        let text = fill(template, &ctx.plan.system.keyboard);
        let path = format!("{}/{}", ctx.home(), file.target);
        let (folder, _) = path.rsplit_once('/').unwrap_or((&path, ""));

        let now = ctx.runner.run(&ctx.as_user(&["cat", &path]))?;
        if now.status == 0 && now.stdout == text {
            continue;
        }
        if now.status == 0 {
            let date = Cmd::new("date", &["+%Y%m%d-%H%M%S"]);
            let date = ctx.runner.check(&date)?.stdout;
            let aside = format!("{folder}.bak-{}", date.trim());
            let args = ["mv", "--no-target-directory", folder, &aside];
            ctx.runner.check(&ctx.as_user(&args))?;
        }
        let create = ["mkdir", "--parents", folder];
        ctx.runner.check(&ctx.as_user(&create))?;
        let write = ctx.as_user(&["tee", &path]).stdin(&text);
        ctx.runner.check(&write)?;
    }
    Ok(())
}
