//! 충돌 파일의 텍스트 diff.

use std::path::Path;

use anyhow::Result;
use similar::TextDiff;

/// unified diff. 둘 중 하나라도 텍스트(UTF-8)가 아니면 None.
pub fn unified(local: &Path, remote: &Path) -> Result<Option<String>> {
    let (Ok(a), Ok(b)) = (
        String::from_utf8(std::fs::read(local)?),
        String::from_utf8(std::fs::read(remote)?),
    ) else {
        return Ok(None);
    };
    Ok(Some(
        TextDiff::from_lines(&a, &b)
            .unified_diff()
            .context_radius(3)
            .header("로컬", "서버")
            .to_string(),
    ))
}
