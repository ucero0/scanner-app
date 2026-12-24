/// The key that releases are signed with, the second line of `minisign.pub`.
/// With `None`, only the SHA-256 over HTTPS would protect an update.
/// See "Signing" in `docs/RELEASING.md`. The release workflow reads this file too.
pub const PUBLIC_KEY: Option<&str> =
    Some("RWSsRg704PJlkRyxvcOelbfvwvZ/1EolAUBXWN49FWRa0RHOQitCAo3I");
