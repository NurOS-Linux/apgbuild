use crate::metadata::Metadata;

pub fn print_text(metadata: &Metadata) {
    println!("name: {}", metadata.name);
    println!("version: {}", metadata.version);
    println!("type: {}", metadata.package_type);
    println!(
        "architecture: {}",
        metadata.architecture.as_deref().unwrap_or("")
    );
    println!("description: {}", metadata.description);
    println!("maintainer: {}", metadata.maintainer);
    println!("license: {}", metadata.license.as_deref().unwrap_or(""));
    println!("homepage: {}", metadata.homepage);
    println!("tags: {}", metadata.tags.join(", "));
    println!("dependencies: {}", metadata.dependencies.join(", "));
    println!("conflicts: {}", metadata.conflicts.join(", "));
    println!("provides: {}", metadata.provides.join(", "));
    println!("replaces: {}", metadata.replaces.join(", "));
    println!("conf: {}", metadata.conf.join(", "));
}
