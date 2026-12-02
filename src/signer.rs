use std::fs;
use std::io::Read;
use std::path::Path;

use dryoc::sign::{IncrementalSigner, PublicKey, SecretKey, Signature, SigningKeyPair};
use dryoc::types::Bytes;

use crate::error::{self, ApgError, Result};

pub fn generate_keypair() -> SigningKeyPair<PublicKey, SecretKey> {
    SigningKeyPair::gen()
}

pub fn write_keypair(
    keypair: &SigningKeyPair<PublicKey, SecretKey>,
    public_path: &Path,
    secret_path: &Path,
) -> Result<()> {
    fs::write(public_path, keypair.public_key.as_slice()).map_err(|e| error::io(public_path, e))?;
    write_secret_file(secret_path, keypair.secret_key.as_slice())?;
    set_owner_only_permissions(secret_path)?;
    Ok(())
}

#[cfg(unix)]
fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| error::io(path, e))?;
    file.write_all(bytes).map_err(|e| error::io(path, e))
}

#[cfg(not(unix))]
fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(path, bytes).map_err(|e| error::io(path, e))
}

#[cfg(unix)]
fn set_owner_only_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| error::io(path, e))
}

#[cfg(not(unix))]
fn set_owner_only_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

pub fn write_public_key(public_key: &PublicKey, path: &Path) -> Result<()> {
    fs::write(path, public_key.as_slice()).map_err(|e| error::io(path, e))
}

pub fn load_secret_key(path: &Path) -> Result<SecretKey> {
    let bytes = fs::read(path).map_err(|e| error::io(path, e))?;
    SecretKey::try_from(bytes.as_slice()).map_err(|_| ApgError::InvalidKey(path.to_path_buf()))
}

pub fn load_public_key(path: &Path) -> Result<PublicKey> {
    let bytes = fs::read(path).map_err(|e| error::io(path, e))?;
    PublicKey::try_from(bytes.as_slice()).map_err(|_| ApgError::InvalidKey(path.to_path_buf()))
}

pub fn sign_file(path: &Path, secret_key: &SecretKey) -> Result<Signature> {
    let mut signer = IncrementalSigner::new();
    feed_file(path, &mut signer)?;
    signer
        .finalize::<Signature, SecretKey>(secret_key)
        .map_err(|e| ApgError::Signing(e.to_string()))
}

pub fn verify_file(path: &Path, signature: &Signature, public_key: &PublicKey) -> Result<()> {
    let mut signer = IncrementalSigner::new();
    feed_file(path, &mut signer)?;
    signer
        .verify(signature, public_key)
        .map_err(|e| ApgError::Signing(e.to_string()))
}

fn feed_file(path: &Path, signer: &mut IncrementalSigner) -> Result<()> {
    let mut file = fs::File::open(path).map_err(|e| error::io(path, e))?;
    let mut buffer = [0u8; 65536];
    loop {
        let read = file.read(&mut buffer).map_err(|e| error::io(path, e))?;
        if read == 0 {
            break;
        }
        signer.update(&buffer[..read].to_vec());
    }
    Ok(())
}

pub fn write_signature(signature: &Signature, path: &Path) -> Result<()> {
    fs::write(path, signature.as_slice()).map_err(|e| error::io(path, e))
}

pub fn read_signature(path: &Path) -> Result<Signature> {
    let bytes = fs::read(path).map_err(|e| error::io(path, e))?;
    Signature::try_from(bytes.as_slice()).map_err(|_| ApgError::InvalidKey(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("p.apg");
        fs::write(&package, b"payload").unwrap();
        let keypair = generate_keypair();
        let signature = sign_file(&package, &keypair.secret_key).unwrap();
        verify_file(&package, &signature, &keypair.public_key).unwrap();

        fs::write(&package, b"tampered").unwrap();
        assert!(verify_file(&package, &signature, &keypair.public_key).is_err());
    }

    #[test]
    fn secret_key_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let public_path = dir.path().join("k.pub.key");
        let secret_path = dir.path().join("k.secret");
        let keypair = generate_keypair();
        write_keypair(&keypair, &public_path, &secret_path).unwrap();
        let mode = fs::metadata(&secret_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        load_secret_key(&secret_path).unwrap();
        load_public_key(&public_path).unwrap();
    }
}
