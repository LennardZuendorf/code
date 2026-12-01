//! Workspace ids: `^[a-z0-9][a-z0-9-]{0,62}$` that do not end with `-`.

/// The longest id, in bytes.
pub const MAX_LEN: usize = 63;

/// Checks `id`; the error is one line, ready for `vibe: <msg>`.
pub fn validate(id: &str) -> Result<(), String> {
    let bytes = id.as_bytes();
    let first_ok = bytes
        .first()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let rest_ok = bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
    if bytes.is_empty() {
        return Err("workspace id is empty".to_string());
    }
    if bytes.len() > MAX_LEN {
        return Err(format!(
            "workspace id {id:?} is longer than {MAX_LEN} characters"
        ));
    }
    if !first_ok || !rest_ok || id.ends_with('-') {
        return Err(format!(
            "invalid workspace id {id:?}: use lowercase letters, digits and '-', starting with a letter or digit and not ending with '-'"
        ));
    }
    Ok(())
}

/// The branch a workspace uses when `--branch` is not given.
pub fn default_branch(id: &str) -> String {
    format!("task/{id}")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn validate_rejects() {
        let long = "a".repeat(MAX_LEN + 1);
        for bad in ["", "A", "a/b", "..", "-a", "a-b-", "a b", "a_b", "é", &long] {
            assert!(validate(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn validate_accepts() {
        let longest = "a".repeat(MAX_LEN);
        for ok in ["a", "login-fix", "x1-2", "0", &longest] {
            assert!(validate(ok).is_ok(), "{ok:?} must be accepted");
        }
    }

    #[test]
    fn default_branch_is_task_slash_id() {
        assert_eq!(default_branch("login-fix"), "task/login-fix");
    }
}
