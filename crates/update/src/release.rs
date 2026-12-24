//! The newest release, as GitHub describes it.

use semver::Version;
use serde::Deserialize;

use crate::{UpdateError, Web};

pub(crate) const LATEST: &str = "https://api.github.com/repos/ucero0/scanner-app/releases/latest";
/// All that belongs to a release is here. Another address in the answer counts as
/// missing.
const PAGES: &str = "https://github.com/ucero0/scanner-app/releases/";
pub(crate) const SUMS: &str = "SHA256SUMS.txt";
pub(crate) const SIGNATURE: &str = "SHA256SUMS.txt.minisig";
const MAX_ANSWER: u64 = 1 << 20;
/// It has about 10 MB.
const MAX_PACKAGE: u64 = 200 << 20;

/// A published version with everything that is needed to install it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// In Markdown.
    pub notes: String,
    /// For the browser.
    pub page: String,
    /// The size of the download in bytes.
    pub size: u64,
    pub(crate) package: String,
    pub(crate) sums: String,
    pub(crate) signature: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

impl Release {
    pub(crate) fn latest(web: &dyn Web) -> Result<Self, UpdateError> {
        Self::read(&web.get(LATEST, MAX_ANSWER)?)
    }

    fn read(answer: &[u8]) -> Result<Self, UpdateError> {
        let answer: Answer = serde_json::from_slice(answer).map_err(UpdateError::Answer)?;
        let tag = &answer.tag_name;
        let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))
            .map_err(|e| UpdateError::Answer(serde::de::Error::custom(e)))?;
        let find = |name: &str| {
            let mut assets = answer.assets.iter();
            assets.find(|a| a.name == name && a.browser_download_url.starts_with(PAGES))
        };
        let package = find(&package_name(&version)).filter(|p| p.size <= MAX_PACKAGE);
        let (Some(package), Some(sums)) = (package, find(SUMS)) else {
            return Err(UpdateError::Incomplete(version));
        };
        let page = if answer.html_url.starts_with(PAGES) {
            answer.html_url.clone()
        } else {
            PAGES.to_owned()
        };
        Ok(Self {
            page,
            size: package.size,
            package: package.browser_download_url.clone(),
            sums: sums.browser_download_url.clone(),
            signature: find(SIGNATURE).map(|s| s.browser_download_url.clone()),
            notes: answer.body.unwrap_or_default(),
            version,
        })
    }
}

/// As `packaging/package.ps1` names it.
pub(crate) fn package_name(version: &Version) -> String {
    format!("scanner-app-{version}-windows-x64-portable.zip")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_web::FakeWeb;

    fn read(web: &FakeWeb) -> Result<Release, UpdateError> {
        Release::latest(web)
    }

    #[test]
    fn a_release_is_read() {
        let release = read(&FakeWeb::new("0.2.0")).unwrap();
        assert_eq!(release.version, Version::new(0, 2, 0));
        assert!(release.notes.contains("Better"));
        assert!(release.page.ends_with("/tag/v0.2.0"));
        assert!(release.size > 0);
    }

    #[test]
    fn a_file_that_is_missing_or_elsewhere_or_huge_is_not_used() {
        let change = |from: &str, to: &str| {
            let mut web = FakeWeb::new("0.2.0");
            web.change_answer(from, to);
            read(&web)
        };
        let huge = format!("\"size\":{}", MAX_PACKAGE + 1);
        for (from, to) in [
            ("windows-x64-portable.zip\"", "linux.zip\""),
            ("\"name\":\"SHA256SUMS.txt\"", "\"name\":\"other.txt\""),
            (
                "github.com/ucero0/scanner-app/releases/download",
                "example.com/a",
            ),
            ("\"size\":", &format!("{huge},\"was\":")),
        ] {
            let result = change(from, to);
            assert!(
                matches!(result, Err(UpdateError::Incomplete(_))),
                "{from}: {result:?}"
            );
        }
    }

    #[test]
    fn nonsense_is_an_error() {
        for answer in [
            "",
            "{}",
            "<html>",
            r#"{"tag_name":"new","html_url":"","body":null,"assets":[]}"#,
        ] {
            assert!(matches!(
                Release::read(answer.as_bytes()),
                Err(UpdateError::Answer(_))
            ));
        }
    }
}
