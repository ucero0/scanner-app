//! Whether a download is the published one.

use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};

use crate::release::{Release, package_name};
use crate::{UpdateError, Web};

const MAX_SUMS: u64 = 1 << 16;

/// The SHA-256 that the package must have, from the list of the release. With a
/// key, that list must be signed, and for this version.
pub(crate) fn expected_hash(
    web: &dyn Web,
    release: &Release,
    key: Option<&str>,
) -> Result<String, UpdateError> {
    let sums = web.get(&release.sums, MAX_SUMS)?;
    if let Some(key) = key {
        let address = release.signature.as_ref();
        let signature = web.get(address.ok_or(UpdateError::WrongSignature)?, MAX_SUMS)?;
        check_signature(&sums, &signature, key, release).ok_or(UpdateError::WrongSignature)?;
    }
    let name = package_name(&release.version);
    let sums = String::from_utf8_lossy(&sums);
    let hash = sums.lines().find_map(|line| {
        // As `sha256sum` writes it, with a star for binary files.
        let (hash, file) = line.split_once(' ')?;
        let file = file.trim_start().trim_start_matches('*');
        let is_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (file == name && is_hash).then(|| hash.to_ascii_lowercase())
    });
    hash.ok_or_else(|| UpdateError::Incomplete(release.version.clone()))
}

/// The signature also covers its comment, which names the version. Otherwise an
/// old release could be offered as a new one.
fn check_signature(sums: &[u8], signature: &[u8], key: &str, release: &Release) -> Option<()> {
    let key = PublicKey::from_base64(key).ok()?;
    let signature = Signature::decode(std::str::from_utf8(signature).ok()?).ok()?;
    key.verify(sums, &signature, false).ok()?;
    let tag = format!("v{}", release.version);
    let mut words = signature.trusted_comment().split_whitespace();
    words.any(|word| word == tag).then_some(())
}

/// Passes everything on and calculates its SHA-256.
pub(crate) struct Hashing<W> {
    to: W,
    hash: Sha256,
}

impl<W> Hashing<W> {
    pub fn new(to: W) -> Self {
        let hash = Sha256::new();
        Self { to, hash }
    }

    pub fn finish(self) -> (W, String) {
        let hash = self.hash.finalize();
        (self.to, hash.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl<W: std::io::Write> std::io::Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.to.write(bytes)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.to.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_web::FakeWeb;

    /// Made for this test with a key that was thrown away.
    const KEY: &str = "RWT0sXJDD0fpFX3wFf7LV7ZdOhdoakoNqDJVGuR2+TsrRc7Sp6TjEE+I";
    const SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUT0sXJDD0fpFSZ131ev7llv66ebpnX73YLTOLNaw5DnWZu/KHz4KvFQ964D9gdr7vOIEuH/dnAhPA/VRzXmcTO/qUy194I9yww=
trusted comment: Scanner v0.2.0
e5JZqSfSKSYhmgWDpyI3secHcUewLIAhjkLBLnIuDvzZ2GR/fkql8X8mnWjWBuWM18gQSZzMYrm89hHKifsRCg==";

    /// With a wrong key, no copy of the app could ever update itself again.
    #[test]
    fn the_key_of_the_app_can_be_read() {
        assert!(crate::PUBLIC_KEY.is_some_and(|key| PublicKey::from_base64(key).is_ok()));
    }

    #[test]
    fn a_signature_counts_only_for_its_list_its_version_and_its_key() {
        let sums = "a".repeat(64) + "  scanner-app-0.2.0-windows-x64-portable.zip\n";
        let other_sums = sums.replace("aa ", "ab ");
        let other_key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let new_comment = SIGNATURE.replace("v0.2.0", "v0.3.0");
        let check = |sums: &str, signature: &str, key: &str, version: &str| {
            let release = Release::latest(&FakeWeb::new(version)).unwrap();
            check_signature(sums.as_bytes(), signature.as_bytes(), key, &release).is_some()
        };
        assert!(check(&sums, SIGNATURE, KEY, "0.2.0"));
        assert!(!check(&other_sums, SIGNATURE, KEY, "0.2.0"));
        assert!(!check(&sums, SIGNATURE, KEY, "0.3.0"), "an old release");
        assert!(!check(&sums, &new_comment, KEY, "0.3.0"));
        assert!(!check(&sums, SIGNATURE, other_key, "0.2.0"));
        assert!(!check(&sums, "nonsense", KEY, "0.2.0"));
    }
}
