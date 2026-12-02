use crate::error::{ApgError, Result};
use crate::metadata::Metadata;
use crate::pkgbuild::PkgbuildInfo;

pub struct MapOptions {
    pub arch: String,
    pub package_type: String,
    pub maintainer: String,
    pub tags: Vec<String>,
}

pub fn map_to_metadata(info: &PkgbuildInfo, opts: &MapOptions) -> Result<Metadata> {
    let architecture = map_architecture(&info.arch, &opts.arch)?;
    let package_type = validate_package_type(&opts.package_type)?;

    let license = if info.license.is_empty() {
        None
    } else {
        Some(info.license.join(" AND "))
    };

    let mut conf = Vec::new();
    for path in info.conf.iter().chain(info.backup.iter()) {
        let normalized = normalize_conf_path(path);
        if !conf.contains(&normalized) {
            conf.push(normalized);
        }
    }

    Ok(Metadata {
        name: info.pkgname.clone(),
        version: info.full_version(),
        package_type,
        architecture,
        description: info.pkgdesc.clone(),
        maintainer: opts.maintainer.clone(),
        license,
        tags: opts.tags.clone(),
        homepage: info.url.clone().unwrap_or_default(),
        dependencies: info
            .depends
            .iter()
            .map(|d| normalize_dependency(d))
            .collect(),
        conflicts: info.conflicts.clone(),
        provides: info.provides.clone(),
        replaces: info.replaces.clone(),
        conf,
    })
}

fn validate_package_type(package_type: &str) -> Result<String> {
    match package_type {
        "binary" | "source" | "misc" => Ok(package_type.to_string()),
        other => Err(ApgError::UnsupportedPackageType(other.to_string())),
    }
}

pub fn allow_empty_pkgdir(info: &PkgbuildInfo, package_type: &str) -> bool {
    package_type == "misc" || (!info.has_package_func && info.source.is_empty())
}

fn map_architecture(pkgbuild_arch: &[String], target_arch: &str) -> Result<Option<String>> {
    if pkgbuild_arch.iter().any(|a| a == "any") {
        return Ok(Some("all".to_string()));
    }

    let mapped_target = match target_arch {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "riscv64" => "riscv64",
        other => return Err(ApgError::UnsupportedArchitecture(other.to_string())),
    };

    if pkgbuild_arch.is_empty() || pkgbuild_arch.iter().any(|a| a == mapped_target) {
        Ok(Some(mapped_target.to_string()))
    } else {
        Err(ApgError::UnsupportedArchitecture(format!(
            "PKGBUILD declares arch={:?}, but target is {}",
            pkgbuild_arch, target_arch
        )))
    }
}

fn normalize_dependency(dep: &str) -> String {
    for op in ["==", ">=", "<=", ">", "<", "="] {
        if let Some(pos) = dep.find(op) {
            let (name, rest) = dep.split_at(pos);
            let value = &rest[op.len()..];
            return format!("{} {} {}", name.trim(), op, value.trim());
        }
    }
    dep.trim().to_string()
}

fn normalize_conf_path(path: &str) -> String {
    if path.starts_with('/') || path.starts_with("$HOME") || path.starts_with('~') {
        path.to_string()
    } else {
        format!("/{}", path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normalizes_dependency_operators() {
        assert_eq!(normalize_dependency("foo>=1.2"), "foo >= 1.2");
        assert_eq!(normalize_dependency("foo = 1"), "foo = 1");
        assert_eq!(normalize_dependency(" foo "), "foo");
    }

    #[test]
    fn normalizes_conf_paths() {
        assert_eq!(normalize_conf_path("etc/a.conf"), "/etc/a.conf");
        assert_eq!(normalize_conf_path("/etc/a.conf"), "/etc/a.conf");
        assert_eq!(normalize_conf_path("~/.a"), "~/.a");
    }

    #[test]
    fn maps_architecture() {
        assert_eq!(
            map_architecture(&strings(&["any"]), "x86_64").unwrap(),
            Some("all".to_string())
        );
        assert_eq!(
            map_architecture(&strings(&["x86_64", "aarch64"]), "aarch64").unwrap(),
            Some("aarch64".to_string())
        );
        assert!(map_architecture(&strings(&["aarch64"]), "x86_64").is_err());
        assert!(map_architecture(&[], "mips").is_err());
    }

    #[test]
    fn validates_package_type() {
        assert!(validate_package_type("misc").is_ok());
        assert!(validate_package_type("other").is_err());
    }

    #[test]
    fn empty_pkgdir_rules() {
        let metapackage = PkgbuildInfo::default();
        assert!(allow_empty_pkgdir(&metapackage, "binary"));
        let with_source = PkgbuildInfo {
            source: strings(&["a.tar.gz"]),
            ..Default::default()
        };
        assert!(!allow_empty_pkgdir(&with_source, "binary"));
        assert!(allow_empty_pkgdir(&with_source, "misc"));
    }
}
