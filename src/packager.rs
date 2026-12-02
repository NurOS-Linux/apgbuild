use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use tar::{Builder, Header};

use crate::error::{self, Result};
use crate::metadata::Metadata;
use crate::pkgbuild::InstallHooks;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    Xz,
    Zstd,
}

impl Compression {
    pub fn from_flag(flag: &str) -> Option<Self> {
        match flag {
            "xz" => Some(Compression::Xz),
            "zst" | "zstd" => Some(Compression::Zstd),
            _ => None,
        }
    }
}

pub struct PackageInputs<'a> {
    pub metadata: &'a Metadata,
    pub data_dir: &'a Path,
    pub hooks: &'a InstallHooks,
    pub compression: Compression,
    pub output_path: &'a Path,
}

pub fn build_package(inputs: &PackageInputs) -> Result<()> {
    let path = inputs.output_path;
    let file = File::create(path).map_err(|e| error::io(path, e))?;

    match inputs.compression {
        Compression::Xz => {
            let encoder = xz2::write::XzEncoder::new(file, 9);
            let encoder = write_tar(inputs, encoder)?;
            encoder.finish().map_err(|e| error::io(path, e))?;
        }
        Compression::Zstd => {
            let encoder =
                zstd::stream::write::Encoder::new(file, 19).map_err(|e| error::io(path, e))?;
            let encoder = write_tar(inputs, encoder)?;
            encoder.finish().map_err(|e| error::io(path, e))?;
        }
    }

    Ok(())
}

fn write_tar<W: Write>(inputs: &PackageInputs, writer: W) -> Result<W> {
    let mut builder = Builder::new(writer);
    builder.mode(tar::HeaderMode::Deterministic);

    let metadata_json = serde_json::to_vec_pretty(inputs.metadata)?;
    append_file_bytes(&mut builder, "metadata.json", &metadata_json, 0o644)?;

    append_tree(&mut builder, inputs.data_dir, "data")?;

    for (name, body) in [
        ("pre-install", &inputs.hooks.pre_install),
        ("post-install", &inputs.hooks.post_install),
        ("pre-remove", &inputs.hooks.pre_remove),
        ("post-remove", &inputs.hooks.post_remove),
    ] {
        if let Some(func_source) = body {
            let script = render_hook_script(name, func_source);
            let archive_path = format!("scripts/{}", name);
            append_file_bytes(&mut builder, &archive_path, script.as_bytes(), 0o755)?;
        }
    }

    builder
        .into_inner()
        .map_err(|e| error::io(PathBuf::from("archive"), e))
}

fn append_tree<W: Write>(builder: &mut Builder<W>, path: &Path, archive_path: &str) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|e| error::io(path, e))?;
    let mut header = Header::new_gnu();
    header.set_metadata_in_mode(&meta, tar::HeaderMode::Deterministic);
    header.set_mode(meta.mode() & 0o7777);

    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).map_err(|e| error::io(path, e))?;
        header.set_size(0);
        builder
            .append_link(&mut header, archive_path, &target)
            .map_err(|e| error::io(path, e))
    } else if meta.is_dir() {
        builder
            .append_data(&mut header, format!("{}/", archive_path), io::empty())
            .map_err(|e| error::io(path, e))?;
        let mut entries = fs::read_dir(path)
            .map_err(|e| error::io(path, e))?
            .collect::<io::Result<Vec<_>>>()
            .map_err(|e| error::io(path, e))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let child = format!("{}/{}", archive_path, entry.file_name().to_string_lossy());
            append_tree(builder, &entry.path(), &child)?;
        }
        Ok(())
    } else {
        let file = File::open(path).map_err(|e| error::io(path, e))?;
        builder
            .append_data(&mut header, archive_path, file)
            .map_err(|e| error::io(path, e))
    }
}

fn append_file_bytes<W: Write>(
    builder: &mut Builder<W>,
    archive_path: &str,
    data: &[u8],
    mode: u32,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_cksum();
    builder
        .append_data(&mut header, archive_path, data)
        .map_err(|e| error::io(PathBuf::from(archive_path), e))
}

fn hook_function_name(archive_name: &str) -> &str {
    match archive_name {
        "pre-install" => "pre_install",
        "post-install" => "post_install",
        "pre-remove" => "pre_remove",
        "post-remove" => "post_remove",
        other => other,
    }
}

fn render_hook_script(archive_name: &str, func_source: &str) -> String {
    let func_name = hook_function_name(archive_name);
    format!(
        "#!/bin/bash\nset -e\n\n{}\n\n{} \"$@\"\n",
        func_source.trim(),
        func_name
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn sample_metadata() -> Metadata {
        Metadata {
            name: "t".into(),
            version: "1-1".into(),
            package_type: "binary".into(),
            architecture: Some("all".into()),
            description: String::new(),
            maintainer: "m".into(),
            license: None,
            tags: Vec::new(),
            homepage: String::new(),
            dependencies: Vec::new(),
            conflicts: Vec::new(),
            provides: Vec::new(),
            replaces: Vec::new(),
            conf: Vec::new(),
        }
    }

    #[test]
    fn archive_keeps_modes_and_symlinks() {
        let data = tempfile::tempdir().unwrap();
        let secret = data.path().join("secret");
        fs::write(&secret, "x").unwrap();
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
        let suid = data.path().join("suid");
        fs::write(&suid, "x").unwrap();
        fs::set_permissions(&suid, fs::Permissions::from_mode(0o4755)).unwrap();
        symlink("secret", data.path().join("link")).unwrap();

        let out = tempfile::tempdir().unwrap();
        let output_path = out.path().join("t.apg");
        let metadata = sample_metadata();
        let hooks = InstallHooks::default();
        build_package(&PackageInputs {
            metadata: &metadata,
            data_dir: data.path(),
            hooks: &hooks,
            compression: Compression::Zstd,
            output_path: &output_path,
        })
        .unwrap();

        let decoded = zstd::stream::decode_all(File::open(&output_path).unwrap()).unwrap();
        let mut archive = tar::Archive::new(decoded.as_slice());
        let mut seen = std::collections::HashMap::new();
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            let name = entry.path().unwrap().to_string_lossy().into_owned();
            seen.insert(
                name,
                (entry.header().mode().unwrap(), entry.header().entry_type()),
            );
        }
        assert_eq!(seen["data/secret"].0, 0o600);
        assert_eq!(seen["data/suid"].0, 0o4755);
        assert_eq!(seen["data/link"].1, tar::EntryType::Symlink);
        assert!(seen.contains_key("data/"));
        assert!(seen.contains_key("metadata.json"));
    }

    #[test]
    fn hook_script_calls_function() {
        let script = render_hook_script("post-install", "post_install () {\n echo hi\n}");
        assert!(script.starts_with("#!/bin/bash\nset -e"));
        assert!(script.trim_end().ends_with("post_install \"$@\""));
    }
}
