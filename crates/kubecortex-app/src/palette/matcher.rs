//! Fuzzy matching for the palette. Pure and deterministic (rule A7): the same query and text
//! always give the same score, with no locale or hash order in it.
//!
//! A query is split on spaces and every word must match. A word that appears whole in the text
//! scores high (more at the start of the text or of a word, and for an exact match); a word
//! whose letters appear in order scores low, less for each skipped letter. The numbers only rank
//! results against each other; they mean nothing else.

/// What a word scores for appearing whole in the text.
const SUBSTRING: u32 = 1000;
/// Extra for starting the text.
const AT_START: u32 = 300;
/// Extra for starting a word of the text (after `-`, `/`, `.`, `_` or a space).
const AT_WORD: u32 = 200;
/// Extra when the word is the whole text.
const EXACT: u32 = 500;
/// What a word scores for appearing as letters in order.
const SUBSEQUENCE: u32 = 100;
/// Extra for a letter right after the previous one.
const ADJACENT: u32 = 15;
/// Extra for a letter that starts a word.
const WORD_LETTER: u32 = 10;
/// The most a gap or an offset can take off.
const MAX_PENALTY: usize = 100;

/// Whether `c` separates the words of a name.
fn is_boundary(c: char) -> bool {
    matches!(c, '-' | '/' | '.' | '_' | ' ' | ':')
}

/// The score of `query` against `text`, or `None` when it does not match. An empty query
/// matches everything with 0.
pub(super) fn score(query: &str, text: &str) -> Option<u32> {
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut total: u32 = 0;
    for word in query.split_whitespace() {
        let word: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
        total = total.saturating_add(word_score(&word, &text)?);
    }
    Some(total)
}

fn penalty(amount: usize) -> u32 {
    u32::try_from(amount.min(MAX_PENALTY)).unwrap_or(0)
}

fn word_score(word: &[char], text: &[char]) -> Option<u32> {
    if word.is_empty() {
        return Some(0);
    }
    if let Some(at) = find(text, word) {
        let mut score = SUBSTRING;
        if at == 0 {
            score += AT_START;
        } else if text.get(at - 1).copied().is_some_and(is_boundary) {
            score += AT_WORD;
        }
        if word.len() == text.len() {
            score += EXACT;
        }
        // Earlier and tighter is better.
        score = score.saturating_sub(penalty(at));
        score = score.saturating_sub(penalty((text.len() - word.len()) / 2));
        return Some(score);
    }
    let mut score = SUBSEQUENCE;
    let mut from = 0;
    let mut previous: Option<usize> = None;
    for letter in word {
        let rest = text.get(from..)?;
        let at = from + rest.iter().position(|c| c == letter)?;
        if previous.is_some_and(|p| p + 1 == at) {
            score += ADJACENT;
        } else {
            let gap = at - previous.map_or(0, |p| p + 1);
            score = score.saturating_sub(penalty(gap));
        }
        if at == 0 || text.get(at - 1).copied().is_some_and(is_boundary) {
            score += WORD_LETTER;
        }
        previous = Some(at);
        from = at + 1;
    }
    Some(score)
}

/// The first position of `word` in `text`.
fn find(text: &[char], word: &[char]) -> Option<usize> {
    text.windows(word.len()).position(|window| window == word)
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from the scoring rules above (this module's own contract, not from
    // any outside tool): a whole word beats letters in order, the start of a name beats the
    // middle, an exact name beats a longer one.
    #[test]
    fn a_whole_word_beats_letters_in_order() {
        let whole = score("pay", "payments-api").unwrap_or(0);
        let letters = score("pay", "p-a-y-load").unwrap_or(0);
        assert!(whole > letters, "{whole} vs {letters}");
    }

    #[test]
    fn the_start_of_a_name_beats_a_word_start_beats_the_middle_of_a_word() {
        let exact = score("pods", "pods").unwrap_or(0);
        let start = score("pods", "pods-list").unwrap_or(0);
        let word = score("pods", "all-pods").unwrap_or(0);
        let inside = score("pods", "xpodsx").unwrap_or(0);
        assert!(exact > start && start > word && word > inside);
    }

    #[test]
    fn letters_must_appear_in_order_and_every_word_must_match() {
        assert!(score("ypa", "payments").is_none());
        assert!(score("pmt", "payments").is_some());
        assert!(score("pay api", "payments-api").is_some());
        assert!(score("pay zzz", "payments-api").is_none());
    }

    #[test]
    fn case_is_ignored_and_an_empty_query_matches_everything_with_zero() {
        assert_eq!(score("", "Anything"), Some(0));
        assert_eq!(score("   ", "Anything"), Some(0));
        assert_eq!(score("PODS", "pods"), score("pods", "PODS"));
        assert!(score("PODS", "pods").is_some());
    }

    #[test]
    fn the_score_does_not_depend_on_anything_but_its_inputs() {
        assert_eq!(
            score("chk pay", "checkout/payments-api"),
            score("chk pay", "checkout/payments-api")
        );
    }
}
