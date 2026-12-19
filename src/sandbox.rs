use std::path::Path;

use crate::error::Result;
use crate::pkgbuild::bash_run_streaming;

pub enum Sandbox {
    Host,
}

pub fn run_script(sandbox: &Sandbox, script: &str, args: &[&str], cwd: &Path) -> Result<()> {
    match sandbox {
        Sandbox::Host => bash_run_streaming(script, args, cwd),
    }
}
