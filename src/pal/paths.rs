use crate::R;
use std::path::PathBuf;
/// Compare existing inputs and not-yet-created outputs through the nearest existing ancestor.
pub(crate) fn canonical_key(p: &std::path::Path) -> R<std::path::PathBuf> {
    let absolute = std::path::absolute(p)?;
    // Canonicalizing a Windows named pipe connects to the sole script reader's endpoint.
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = absolute.components().next()
        && let std::path::Prefix::DeviceNS(name) | std::path::Prefix::Verbatim(name) = prefix.kind()
        && name.eq_ignore_ascii_case("pipe")
    {
        return Ok(absolute);
    }
    for base in absolute.ancestors() {
        if let Ok(mut key) = base.canonicalize() {
            for part in absolute.strip_prefix(base)?.components() {
                if part == std::path::Component::ParentDir {
                    key.pop();
                } else {
                    key.push(part);
                }
            }
            return Ok(path_key(key));
        }
    }
    Ok(absolute)
}

pub(crate) fn path_key(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    let path = PathBuf::from(path.to_string_lossy().to_lowercase());
    path
}
pub(crate) fn text_key(path: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(windows)]
    return path.to_lowercase().into();
    #[cfg(not(windows))]
    path.into()
}
