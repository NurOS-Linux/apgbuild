use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{self, ApgError, Result};
use crate::pkgbuild::PkgbuildInfo;
use crate::sandbox::{self, Sandbox};

const BUILD_SCRIPT: &str = r#"
set -euo pipefail
STARTDIR="$1"
RECIPE_PATH="$2"
SRCDIR="$3"
PKGDIR="$4"
PKGVER="$5"
PKGREL="$6"
CARCH="${7:-x86_64}"
: "${MAKEFLAGS:=-j$(nproc)}"
: "${NINJAFLAGS:=-j$(nproc)}"
export MAKEFLAGS
export NINJAFLAGS
cd "$STARTDIR"
source "$RECIPE_PATH"
pkgver="$PKGVER"
pkgrel="$PKGREL"
srcdir="$SRCDIR"
pkgdir="$PKGDIR"
startdir="$STARTDIR"
cd "$srcdir"
if declare -f prepare >/dev/null 2>&1; then
  prepare
fi
cd "$srcdir"
if declare -f build >/dev/null 2>&1; then
  build
fi
cd "$srcdir"
if declare -f package >/dev/null 2>&1; then
  package
fi
"#;

pub struct BuildOutput {
    pub pkgdir: PathBuf,
    _tempdir: tempfile::TempDir,
}

pub fn run_build_and_package(
    startdir: &Path,
    recipe_path: &Path,
    srcdir: &Path,
    info: &PkgbuildInfo,
    arch: &str,
    allow_empty: bool,
    sandbox: &Sandbox,
) -> Result<BuildOutput> {
    let tempdir = tempfile::Builder::new()
        .prefix("apgbuild-pkgdir-")
        .tempdir()
        .map_err(|e| error::io(std::env::temp_dir(), e))?;
    let pkgdir = tempdir.path().join("pkg");
    fs::create_dir_all(&pkgdir).map_err(|e| error::io(&pkgdir, e))?;

    sandbox::run_script(
        sandbox,
        BUILD_SCRIPT,
        &[
            error::path_str(startdir)?,
            error::path_str(recipe_path)?,
            error::path_str(srcdir)?,
            error::path_str(&pkgdir)?,
            &info.pkgver,
            &info.pkgrel,
            arch,
        ],
        startdir,
        &pkgdir,
        arch,
    )?;

    let has_entries = fs::read_dir(&pkgdir)
        .map_err(|e| error::io(&pkgdir, e))?
        .next()
        .is_some();
    if !has_entries && !allow_empty {
        return Err(ApgError::EmptyPkgdir);
    }

    Ok(BuildOutput {
        pkgdir,
        _tempdir: tempdir,
    })
}
