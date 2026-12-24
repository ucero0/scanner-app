/// The key that releases are signed with, the second line of `minisign.pub`.
/// `None` until there is one: then only the SHA-256 over HTTPS protects an update.
/// See "Signing" in `docs/RELEASING.md`. The release workflow reads this file too.
pub const PUBLIC_KEY: Option<&str> = None;
