//! Reads releases from GitHub over HTTPS, with the encryption, certificates and
//! proxy of Windows.

use std::io::{self, Read, Write};
use std::time::Duration;

use update::{Web, WebError};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, Error};

const PATIENCE: Duration = Duration::from_secs(15);

pub struct Https {
    agent: Agent,
}

impl Https {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        // The request says nothing about the user, the scanner or the version.
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .user_agent("scanner-app")
            .timeout_connect(Some(PATIENCE))
            .timeout_recv_response(Some(PATIENCE))
            .timeout_per_read(Some(PATIENCE))
            .build();
        Self {
            agent: config.into(),
        }
    }

    fn open(&self, url: &str) -> Result<Body, WebError> {
        let answer = self.agent.get(url).call().map_err(|error| match error {
            Error::StatusCode(code) => WebError::Refused(code),
            error => WebError::Unreachable(error.into()),
        })?;
        Ok(answer.into_body())
    }
}

impl Default for Https {
    fn default() -> Self {
        Self::new()
    }
}

impl Web for Https {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, WebError> {
        let mut answer = Vec::new();
        self.download(url, limit, &mut answer)?;
        Ok(answer)
    }

    fn download(&self, url: &str, limit: u64, to: &mut dyn Write) -> Result<(), WebError> {
        // One byte more shows that there is more.
        let mut body = self.open(url)?.into_reader().take(limit + 1);
        let mut piece = vec![0; 1 << 16];
        let mut length = 0;
        loop {
            let read = match body.read(&mut piece) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(WebError::Unreachable(error.into())),
            };
            length += read as u64;
            if length > limit {
                return Err(WebError::TooLong);
            }
            to.write_all(&piece[..read]).map_err(WebError::Write)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use update::{Updates, Version};

    use super::*;

    #[test]
    fn an_address_without_encryption_is_refused() {
        let result = Https::new().get("http://localhost/", 10);
        assert!(matches!(result, Err(WebError::Unreachable(_))));
    }

    /// Needs the internet, so `check.ps1` leaves it out.
    #[test]
    #[ignore = "asks GitHub"]
    fn github_answers_and_long_answers_are_refused() {
        let web = Https::new();
        let address = "https://api.github.com/repos/ucero0/scanner-app";
        assert!(web.get(address, 1 << 20).unwrap().starts_with(b"{"));
        assert!(matches!(web.get(address, 10), Err(WebError::TooLong)));
        let missing = web.get(&format!("{address}/nothing-here"), 1 << 20);
        assert!(matches!(missing, Err(WebError::Refused(404))));
    }

    /// Replaces a made-up program in a temporary folder with the newest release.
    #[test]
    #[ignore = "loads a release from GitHub"]
    fn the_published_release_can_be_installed() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("scanner-app.exe");
        std::fs::write(&program, "old").unwrap();
        let updates = Updates {
            web: Arc::new(Https::new()),
            program: program.clone(),
            version: Version::new(0, 0, 1),
            key: update::PUBLIC_KEY,
        };
        let release = updates.check().unwrap().unwrap();
        let staged = updates.download(&release, &|_| true).unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"old");
        staged.install().unwrap();
        assert!(std::fs::read(&program).unwrap().starts_with(b"MZ"));
        assert!(folder.path().join("THIRD-PARTY-LICENSES.txt").is_file());
        assert!(!folder.path().join("scans").exists());
    }
}
