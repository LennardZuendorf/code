//! The one copy of the review skill's static instructions.
//!
//! `review/SKILL.md` is embedded here and sliced between `<!-- vibe:review:* -->`
//! fences. Nothing in this crate repeats the prose: a fence that is missing or
//! empty is a loud failure, never a blank prompt.
use crate::blocks;

/// The shipped skill, byte for byte.
pub const TEXT: &str = include_str!("../../../../review/SKILL.md");

/// A whole-line marker must appear in [`TEXT`]. This is checked at compile time
/// so deleting a fence cannot reach a run.
#[allow(dead_code)] // used by the const block below, which dead_code analysis does not count
const fn has(hay: &str, needle: &str) -> bool {
    let hay = hay.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    if needle.len() > hay.len() {
        return false;
    }
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let mut j = 0;
        while j < needle.len() && hay[i + j] == needle[j] {
            j += 1;
        }
        if j == needle.len() {
            return true;
        }
        i += 1;
    }
    false
}

const _: () = {
    assert!(has(TEXT, "<!-- vibe:review:invariant -->"));
    assert!(has(TEXT, "<!-- /vibe:review:invariant -->"));
    assert!(has(TEXT, "<!-- vibe:review:role -->"));
    assert!(has(TEXT, "<!-- /vibe:review:role -->"));
    assert!(has(TEXT, "<!-- vibe:review:verifier -->"));
    assert!(has(TEXT, "<!-- /vibe:review:verifier -->"));
    assert!(has(TEXT, "<!-- vibe:review:stage-s1 -->"));
    assert!(has(TEXT, "<!-- /vibe:review:stage-s1 -->"));
    assert!(has(TEXT, "<!-- vibe:review:stage-s2 -->"));
    assert!(has(TEXT, "<!-- /vibe:review:stage-s2 -->"));
    assert!(has(TEXT, "<!-- vibe:review:stage-s3 -->"));
    assert!(has(TEXT, "<!-- /vibe:review:stage-s3 -->"));
    assert!(has(TEXT, "<!-- vibe:review:rubric -->"));
    assert!(has(TEXT, "<!-- /vibe:review:rubric -->"));
    assert!(has(TEXT, "<!-- vibe:review:contract-reviewer -->"));
    assert!(has(TEXT, "<!-- /vibe:review:contract-reviewer -->"));
    assert!(has(TEXT, "<!-- vibe:review:contract-verifier -->"));
    assert!(has(TEXT, "<!-- /vibe:review:contract-verifier -->"));
    assert!(has(TEXT, "<!-- vibe:review:task-verifier -->"));
    assert!(has(TEXT, "<!-- /vibe:review:task-verifier -->"));
    assert!(has(TEXT, "<!-- vibe:review:reraised -->"));
    assert!(has(TEXT, "<!-- /vibe:review:reraised -->"));
};

/// The body of `<!-- <id> -->` … `<!-- /<id> -->`, marker lines excluded.
///
/// Panics with the marker's name when it is absent or blank: an empty rubric
/// that still runs is the failure this exists to prevent.
pub fn section(id: &str) -> String {
    let body = blocks::extract(TEXT, id).unwrap_or_else(|| {
        panic!("review/SKILL.md: missing marker block `{id}` (expected `<!-- {id} -->` and `<!-- /{id} -->`)")
    });
    let body = body.trim_matches('\n').to_string();
    assert!(
        !body.trim().is_empty(),
        "review/SKILL.md: marker block `{id}` is empty"
    );
    body
}
