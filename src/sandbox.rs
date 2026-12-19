use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use crate::error::{self, ApgError, Result};
use crate::pkgbuild::bash_run_streaming;

pub enum Sandbox {
    Host,
    Container { runtime: String, image: String },
}

pub fn run_script(
    sandbox: &Sandbox,
    script: &str,
    args: &[&str],
    startdir: &Path,
    pkgdir: &Path,
    arch: &str,
) -> Result<()> {
    match sandbox {
        Sandbox::Host => bash_run_streaming(script, args, startdir),
        Sandbox::Container { runtime, image } => {
            run_in_container(runtime, image, script, args, startdir, pkgdir, arch)
        }
    }
}

fn container_platform(arch: &str) -> Result<&'static str> {
    match arch {
        "x86_64" => Ok("linux/amd64"),
        "aarch64" => Ok("linux/arm64"),
        "riscv64" => Ok("linux/riscv64"),
        other => Err(ApgError::UnsupportedArchitecture(other.to_string())),
    }
}

fn run_in_container(
    runtime: &str,
    image: &str,
    script: &str,
    args: &[&str],
    startdir: &Path,
    pkgdir: &Path,
    arch: &str,
) -> Result<()> {
    let owner = std::fs::metadata(pkgdir).map_err(|e| error::io(pkgdir, e))?;
    let startdir_str = error::path_str(startdir)?;
    let pkgdir_str = error::path_str(pkgdir)?;

    let mut command = Command::new(runtime);
    command
        .arg("run")
        .arg("--rm")
        .arg("--platform")
        .arg(container_platform(arch)?)
        .arg("--user")
        .arg(format!("{}:{}", owner.uid(), owner.gid()))
        .arg("-e")
        .arg("HOME=/tmp")
        .arg("-v")
        .arg(format!("{0}:{0}", startdir_str))
        .arg("-v")
        .arg(format!("{0}:{0}", pkgdir_str));

    if let Some(parent) = startdir.parent() {
        let files_dir = parent.join("files");
        if files_dir.is_dir() {
            let files_str = error::path_str(&files_dir)?;
            command.arg("-v").arg(format!("{0}:{0}:ro", files_str));
        }
    }

    let status = command
        .arg("-w")
        .arg(startdir_str)
        .arg(image)
        .arg("bash")
        .arg("--noprofile")
        .arg("--norc")
        .arg("-c")
        .arg(script)
        .arg("apgbuild")
        .args(args)
        .status()
        .map_err(|e| ApgError::ContainerSpawn(runtime.to_string(), e))?;

    if !status.success() {
        return Err(ApgError::BuildFailed(status.to_string()));
    }
    Ok(())
}
