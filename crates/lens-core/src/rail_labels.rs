//! Rail labels and badge letters that tell listed contexts apart (UXR-C2 in
//! `docs/plans/ux-recheck.md`, rule C5: the UI draws what it is given).
//!
//! A tile's label used to be the first dash segment of the name, so `prod-a` and `prod-b` both
//! read "prod", and the same cluster name in two regions read the same twice. Here each listed
//! context gets a label and letters, tried in steps until no other listed context has the same
//! one at that step. The steps are the mock's (`LONG_CTX` in `design/mock/index.html`, whose rule
//! is "first segment if unique; else first·last; else 3 letters·region; else 3 letters·account's
//! last 4 digits"):
//!
//! 1. the first word of the display name (`staging-eu` is "staging");
//! 2. the first and last words, `first·last`, cut to 9 characters (`data·prod`);
//! 3. the first 3 letters and the short region (`pay·euw1`);
//! 4. the first 3 letters and the account's last 4 digits (`ord·3333`).
//!
//! The letters follow the same steps: the usual initials ([`crate::initials`]), then the first
//! letters of the first and last words, then the name's letter and the region's, then the name's
//! letter and the account's last digit. Two contexts no step tells apart (the same display name
//! with no place in their names, as two equal aliases) get their place in the group appended
//! (`app·2`): our choice, so the rail never shows two equal labels.

use crate::context_display::ContextDisplay;

/// Most characters a `first·last` label keeps.
const PAIR_CHARS: usize = 9;

/// The separator between the parts of a label (`pay·euw1`).
const DOT: char = '\u{b7}';

/// One context's rail label and badge letters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailLabel {
    /// The words under the tile.
    pub label: String,
    /// The one or two letters in the badge.
    pub initials: String,
}

/// Labels and letters for `displays`, in order, each one no other listed context has (see the
/// module's steps). Deterministic: the same list gives the same labels (rule A7).
pub fn assign_rail_labels(displays: &[ContextDisplay]) -> Vec<RailLabel> {
    let facts: Vec<Facts> = displays.iter().map(Facts::of).collect();
    let labels = pick(
        &facts,
        &[label_first, label_pair, label_region, label_account],
        |f, place| format!("{}{DOT}{place}", f.first()),
    );
    let letters = pick(
        &facts,
        &[
            initials_usual,
            initials_pair,
            initials_region,
            initials_account,
        ],
        |f, place| format!("{}{place}", f.letter()),
    );
    labels
        .into_iter()
        .zip(letters)
        .map(|(label, initials)| RailLabel { label, initials })
        .collect()
}

/// What the steps read from one context.
struct Facts {
    name: String,
    words: Vec<String>,
    region: Option<String>,
    account: Option<String>,
}

impl Facts {
    fn of(display: &ContextDisplay) -> Self {
        let words = display
            .name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        let (region, account) = eks_place(&display.full).unzip();
        Self {
            name: display.name.clone(),
            words,
            region,
            account,
        }
    }

    fn first(&self) -> &str {
        self.words
            .first()
            .map_or(self.name.as_str(), String::as_str)
    }

    fn first3(&self) -> String {
        self.first().chars().take(3).collect()
    }

    fn letter(&self) -> String {
        self.first()
            .chars()
            .take(1)
            .collect::<String>()
            .to_uppercase()
    }
}

type Step = fn(&Facts) -> Option<String>;

/// For each context, the first step whose answer no other context shares at that step. When no
/// step tells it apart, `fallback` gets its place (from 1) among those with its first answer.
fn pick(facts: &[Facts], steps: &[Step], fallback: fn(&Facts, usize) -> String) -> Vec<String> {
    let answers: Vec<Vec<Option<String>>> = steps
        .iter()
        .map(|step| facts.iter().map(step).collect())
        .collect();
    facts
        .iter()
        .enumerate()
        .map(|(i, fact)| {
            for column in &answers {
                if let Some(Some(mine)) = column.get(i) {
                    let shared = column
                        .iter()
                        .enumerate()
                        .any(|(j, other)| j != i && other.as_ref() == Some(mine));
                    if !shared {
                        return mine.clone();
                    }
                }
            }
            let place = answers.first().map_or(1, |column| {
                let mine = column.get(i).cloned().flatten();
                column
                    .iter()
                    .take(i + 1)
                    .filter(|other| **other == mine)
                    .count()
            });
            fallback(fact, place)
        })
        .collect()
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a `Step`: every step has the same signature"
)]
fn label_first(f: &Facts) -> Option<String> {
    Some(f.first().to_owned())
}

fn label_pair(f: &Facts) -> Option<String> {
    match f.words.as_slice() {
        [first, .., last] => Some(
            format!("{first}{DOT}{last}")
                .chars()
                .take(PAIR_CHARS)
                .collect(),
        ),
        [] | [_] => None,
    }
}

fn label_region(f: &Facts) -> Option<String> {
    let short = short_region(f.region.as_deref()?)?;
    Some(format!("{}{DOT}{short}", f.first3()))
}

fn label_account(f: &Facts) -> Option<String> {
    Some(format!(
        "{}{DOT}{}",
        f.first3(),
        last_digits(f.account.as_deref()?, 4)
    ))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a `Step`: every step has the same signature"
)]
fn initials_usual(f: &Facts) -> Option<String> {
    Some(crate::initials(&f.name))
}

fn initials_pair(f: &Facts) -> Option<String> {
    match f.words.as_slice() {
        [first, .., last] => Some(
            first
                .chars()
                .take(1)
                .chain(last.chars().take(1))
                .collect::<String>()
                .to_uppercase(),
        ),
        [] | [_] => None,
    }
}

fn initials_region(f: &Facts) -> Option<String> {
    let region = f.region.as_deref()?.chars().next()?;
    Some(format!("{}{}", f.letter(), region.to_uppercase()))
}

fn initials_account(f: &Facts) -> Option<String> {
    Some(format!(
        "{}{}",
        f.letter(),
        last_digits(f.account.as_deref()?, 1)
    ))
}

fn last_digits(account: &str, n: usize) -> String {
    let count = account.chars().count();
    account.chars().skip(count.saturating_sub(n)).collect()
}

/// The region and account of an EKS cluster ARN
/// (`arn:<partition>:eks:<region>:<account>:cluster/<name>`), the same form `ContextDisplay`
/// recognises.
fn eks_place(full: &str) -> Option<(String, String)> {
    let mut parts = full.splitn(6, ':');
    let (arn, _partition, service, region, account, resource) = (
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    let valid = arn == "arn"
        && service == "eks"
        && !region.is_empty()
        && !account.is_empty()
        && resource.starts_with("cluster/");
    valid.then(|| (region.to_owned(), account.to_owned()))
}

/// An AWS region in the short form AWS uses in Availability Zone ids: `eu-west-1` is `euw1`,
/// `us-east-1` is `use1`, `ap-southeast-2` is `apse2`. `None` for a region not of the form
/// `<area>-<direction>-<number>` with a known direction.
fn short_region(region: &str) -> Option<String> {
    let parts: Vec<&str> = region.split('-').collect();
    let [area, direction, number] = parts.as_slice() else {
        return None;
    };
    if area.is_empty() || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let short = match *direction {
        "north" => "n",
        "south" => "s",
        "east" => "e",
        "west" => "w",
        "central" => "c",
        "northeast" => "ne",
        "northwest" => "nw",
        "southeast" => "se",
        "southwest" => "sw",
        _ => return None,
    };
    Some(format!("{area}{short}{number}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<(String, String)> {
        let displays: Vec<_> = names.iter().map(|n| ContextDisplay::of(n, None)).collect();
        assign_rail_labels(&displays)
            .into_iter()
            .map(|l| (l.label, l.initials))
            .collect()
    }

    // derived: the mock's four demo contexts followed by its long set (`CONTEXTS`, `LONG_CTX` in
    // design/mock/index.html), worked through the steps by hand:
    // - kind-dev, staging-eu, prod-payments, edge-lab: first words kind, staging, prod, edge are
    //   unique (step 1), initials KD, SE, PP, EL unique. These three cases are the retired
    //   `tile_label` test's (`prod-payments` shows "prod", `kind-dev` "kind"), kept here because
    //   UXR-C2 replaces that function.
    // - payments (eu-west-1) and payments (us-east-1): first word "payments" shared; one word, so
    //   no pair; region step: "pay·euw1", "pay·use1" (AWS AZ id short forms). Initials PA shared,
    //   no pair, region letters P+E, P+U.
    // - orders (eu-west-1, account …3333) and orders (eu-west-1, account …6666): the region step
    //   gives "ord·euw1" twice, so the account step: "ord·3333", "ord·6666"; letters O3, O6.
    // - data-platform-prod and data-platform-dev: "data" shared; pairs "data·prod" (9 chars) and
    //   "data·dev"; initials DP shared at step 1, pair letters DP and DD.
    // - analytics (GKE): "analytics", AN. team-a-…: "team", TA.
    // The mock draws exactly these labels and letters.
    #[test]
    fn the_mocks_long_set_gets_the_mocks_labels() {
        let got = labels(&[
            "kind-dev",
            "staging-eu",
            "prod-payments",
            "edge-lab",
            "arn:aws:eks:eu-west-1:111122223333:cluster/payments",
            "arn:aws:eks:us-east-1:111122223333:cluster/payments",
            "arn:aws:eks:eu-west-1:111122223333:cluster/orders",
            "arn:aws:eks:eu-west-1:444455556666:cluster/orders",
            "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-prod",
            "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-dev",
            "gke_example-data_europe-west4_analytics",
            "team-a-shared-services-admin@corp-k8s-07.example.internal",
        ]);
        let want = [
            ("kind", "KD"),
            ("staging", "SE"),
            ("prod", "PP"),
            ("edge", "EL"),
            ("pay\u{b7}euw1", "PE"),
            ("pay\u{b7}use1", "PU"),
            ("ord\u{b7}3333", "O3"),
            ("ord\u{b7}6666", "O6"),
            ("data\u{b7}prod", "DP"),
            ("data\u{b7}dev", "DD"),
            ("analytics", "AN"),
            ("team", "TA"),
        ];
        let want: Vec<_> = want
            .iter()
            .map(|(l, i)| ((*l).to_owned(), (*i).to_owned()))
            .collect();
        assert_eq!(got, want);
    }

    // derived: UXR-C2's own example: `prod-a` and `prod-b` both read "prod" before; step 2 gives
    // "prod·a" and "prod·b". A lone context keeps its first word ("lab", the old third case).
    #[test]
    fn two_names_with_one_first_word_get_first_and_last() {
        let got = labels(&["prod-a", "prod-b", "lab"]);
        assert_eq!(got[0].0, "prod\u{b7}a");
        assert_eq!(got[1].0, "prod\u{b7}b");
        assert_eq!(got[2].0, "lab");
    }

    // derived: the module's fallback: two equal names with no place get their place in the group.
    #[test]
    fn names_no_step_tells_apart_are_numbered() {
        let got = labels(&["app", "app"]);
        assert_eq!(got[0].0, "app\u{b7}1");
        assert_eq!(got[1].0, "app\u{b7}2");
        assert_eq!((got[0].1.as_str(), got[1].1.as_str()), ("A1", "A2"));
    }

    // derived: the mock's drawn labels give `eu-west-1` as "euw1" and `us-east-1` as "use1" (area,
    // direction letter, number). `ap-southeast-2` as "apse2" follows the same rule with AWS's
    // two-letter compound directions as used in Availability Zone ids (recalled, not re-read:
    // pending an observed source). A region of another shape (GKE's `europe-west4`) has none.
    #[test]
    fn aws_regions_shorten_like_az_ids() {
        assert_eq!(short_region("eu-west-1").as_deref(), Some("euw1"));
        assert_eq!(short_region("us-east-1").as_deref(), Some("use1"));
        assert_eq!(short_region("ap-southeast-2").as_deref(), Some("apse2"));
        assert_eq!(short_region("europe-west4"), None);
        assert_eq!(short_region("us-gov-west-1"), None);
    }
}
