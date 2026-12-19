use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApgError {
    #[error("PKGBUILD not found at {0}")]
    PkgbuildNotFound(PathBuf),

    #[error("failed to run bash helper: {0}")]
    BashSpawn(#[source] std::io::Error),

    #[error("bash helper exited with status {status}\nstderr:\n{stderr}")]
    BashFailed { status: String, stderr: String },

    #[error("failed to run container runtime '{0}': {1}")]
    ContainerSpawn(String, #[source] std::io::Error),

    #[error("failed to parse declare -p output: {0}")]
    DeclareParse(String),

    #[error("required PKGBUILD variable '{0}' is missing")]
    MissingVariable(String),

    #[error("unsupported architecture '{0}'")]
    UnsupportedArchitecture(String),

    #[error("unsupported package type '{0}', expected 'binary', 'source' or 'misc'")]
    UnsupportedPackageType(String),

    #[error("package() produced no files in pkgdir, nothing to package")]
    EmptyPkgdir,

    #[error("build script exited with status {0}")]
    BuildFailed(String),

    #[error("unsupported source '{0}': only local files and http(s) URLs are supported")]
    UnsupportedSource(String),

    #[error("source file '{0}' not found next to the recipe or in ../files")]
    SourceNotFound(String),

    #[error("failed to extract archive {0}")]
    ExtractFailed(PathBuf),

    #[error("{0}")]
    UnsupportedRecipe(String),

    #[error("source '{0}' is not in the cache and --offline was given")]
    NotCached(String),

    #[error("path is not valid UTF-8: {0}")]
    NonUtf8Path(PathBuf),

    #[error("failed to download source '{0}': {1}")]
    Download(String, String),

    #[error("checksum mismatch for source '{name}': expected {expected}, got {actual}")]
    ChecksumMismatch {
        name: String,
        expected: String,
        actual: String,
    },

    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("signing error: {0}")]
    Signing(String),

    #[error("{0}")]
    InvalidArgument(String),

    #[error("invalid key file at {0}")]
    InvalidKey(PathBuf),
}

pub type Result<T> = std::result::Result<T, ApgError>;

pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> ApgError {
    ApgError::Io {
        path: path.into(),
        source,
    }
}

pub fn path_str(path: &std::path::Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| ApgError::NonUtf8Path(path.to_path_buf()))
}
