use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{self, ApgError, Result};
use crate::pkgbuild::bash_run_streaming;

pub enum Sandbox {
    Host,
    Container { runtime: String, image: String },
    Rootfs { dir: PathBuf },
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
        Sandbox::Rootfs { dir } => run_in_rootfs(dir, script, args, startdir, pkgdir),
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

    command.arg("-w").arg(startdir_str).arg(image);
    run_bash(command, runtime, script, args)
}

fn run_in_rootfs(
    rootfs: &Path,
    script: &str,
    args: &[&str],
    startdir: &Path,
    pkgdir: &Path,
) -> Result<()> {
    let rootfs_str = error::path_str(rootfs)?;
    let startdir_str = error::path_str(startdir)?;
    let pkgdir_str = error::path_str(pkgdir)?;

    let mut command = Command::new("bwrap");
    command
        .arg("--die-with-parent")
        .arg("--unshare-user")
        .arg("--unshare-pid")
        .arg("--unshare-ipc")
        .arg("--ro-bind")
        .arg(rootfs_str)
        .arg("/")
        .arg("--dev")
        .arg("/dev")
        .arg("--proc")
        .arg("/proc")
        .arg("--tmpfs")
        .arg("/tmp")
        .arg("--setenv")
        .arg("HOME")
        .arg("/tmp")
        .arg("--bind")
        .arg(startdir_str)
        .arg(startdir_str)
        .arg("--bind")
        .arg(pkgdir_str)
        .arg(pkgdir_str);

    if let Some(parent) = startdir.parent() {
        let files_dir = parent.join("files");
        if files_dir.is_dir() {
            let files_str = error::path_str(&files_dir)?;
            command.arg("--ro-bind").arg(files_str).arg(files_str);
        }
    }

    command.arg("--chdir").arg(startdir_str);
    run_bash(command, "bwrap", script, args)
}

fn run_bash(mut command: Command, program: &str, script: &str, args: &[&str]) -> Result<()> {
    let status = command
        .arg("bash")
        .arg("--noprofile")
        .arg("--norc")
        .arg("-c")
        .arg(script)
        .arg("apgbuild")
        .args(args)
        .status()
        .map_err(|e| ApgError::SandboxSpawn(program.to_string(), e))?;

    if !status.success() {
        return Err(ApgError::BuildFailed(status.to_string()));
    }
    Ok(())
}
