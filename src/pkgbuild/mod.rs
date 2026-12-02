pub mod bash;
pub mod model;
pub mod parser;

pub use bash::run_bash_streaming as bash_run_streaming;
pub use model::{InstallHooks, PkgbuildInfo};
pub use parser::{extract_maintainer_comment, find_recipe, parse_pkgbuild};
