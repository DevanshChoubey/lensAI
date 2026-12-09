//! A command's printed answer into a [`TriageResult`] (design section 3: "output parsed into a
//! closed `TriageVerdict` plus a one-line reason. Anything unparseable is `NotTriaged`").
//!
//! The command is asked for exactly two lines:
//!
//! ```text
//! VERDICT: NEEDS_ATTENTION | CAN_WAIT | NOISE
//! REASON: one sentence
//! ```
//!
//! Accepted: terminal escapes stripped; leading markdown decoration (`*`, `_`, `` ` ``, `>`, `-`,
//! `#`) before a key and around a value; the key in any case; the token in any case with `-` or
//! space for `_`. Not accepted, so `NotTriaged`: no `VERDICT` line, more than one, a token that is
//! not one of the three, no `REASON`, more than one, or an empty one. The reason is masked and cut
//! to [`REASON_MAX`] characters. Nothing is inferred from prose.

use super::text::{one_line, strip_ansi};
use kubecortex_core::sre::{TriageResult, TriageVerdict};

/// The most characters of a reason kept.
pub const REASON_MAX: usize = 200;

const DECOR: [char; 8] = ['*', '_', '`', '>', '-', '#', ' ', '\t'];

/// The value after `key:` on `line`, when the line is that field.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let t = line.trim().trim_start_matches(DECOR);
    let (head, rest) = t.split_once(':')?;
    head.trim_matches(DECOR)
        .eq_ignore_ascii_case(key)
        .then(|| rest.trim_matches(|c: char| c == '*' || c == '`' || c.is_whitespace()))
}

fn not_triaged(reason: &str) -> TriageResult {
    TriageResult::NotTriaged {
        reason: reason.to_owned(),
    }
}

/// Reads `output` (what the command printed on stdout).
pub fn parse_verdict(output: &str) -> TriageResult {
    let clean = strip_ansi(output);
    if clean.trim().is_empty() {
        return not_triaged("the command printed nothing");
    }
    let verdicts: Vec<&str> = clean.lines().filter_map(|l| field(l, "VERDICT")).collect();
    let reasons: Vec<&str> = clean.lines().filter_map(|l| field(l, "REASON")).collect();
    let verdict = match verdicts.as_slice() {
        [] => return not_triaged("the answer has no VERDICT line"),
        [one] => match TriageVerdict::from_token(one) {
            Some(v) => v,
            None => {
                return not_triaged(
                    "the VERDICT was not one of NEEDS_ATTENTION, CAN_WAIT or NOISE",
                );
            }
        },
        _ => return not_triaged("the answer has more than one VERDICT line"),
    };
    let reason = match reasons.as_slice() {
        [] => return not_triaged("the answer has no REASON line"),
        [one] => one_line(&crate::reads::mask_text(one), REASON_MAX),
        _ => return not_triaged("the answer has more than one REASON line"),
    };
    if reason.is_empty() {
        return not_triaged("the answer has an empty REASON");
    }
    TriageResult::Verdict { verdict, reason }
}
