mod support;

use dali2rust_rules_model::{CompileError, RuleSet};
use support::compile;

const EVERY_KIND: &str = include_str!("stored/every_kind.rules");
const SPLICED: usize = 6_000;
const SOUPS: usize = 6_000;
const NOISES: usize = 6_000;
const LONGEST_SOUP: usize = 40;

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

fn within_the_text(source: &str, error: &CompileError) -> bool {
    let lines: Vec<&str> = source.split('\n').collect();
    let line = (error.line as usize).checked_sub(1).and_then(|at| lines.get(at));
    let columns = line.map(|line| line.chars().count() + 1);
    columns.is_some_and(|last| (1..=last).contains(&(error.column as usize)))
}

fn judged(source: &str) -> Option<RuleSet> {
    let first = compile(source);
    assert_eq!(first, compile(source), "the same text is judged the same way: {source:?}");
    match first {
        Ok(set) => {
            assert_eq!(dali2rust_rules_model::limits::validate(&set), Ok(()), "{source:?}");
            Some(set)
        }
        Err(error) => {
            assert!(within_the_text(source, &error), "{error} is outside of {source:?}");
            assert!(!error.message.is_empty(), "{source:?}");
            None
        }
    }
}

fn words() -> Vec<&'static str> {
    let mut words: Vec<&str> = EVERY_KIND
        .split(|c: char| c.is_whitespace())
        .flat_map(|word| word.split_inclusive(['(', ')', ',', '.', '=']))
        .filter(|word| !word.is_empty())
        .collect();
    words.extend(["99999999999", "0.00001", "-1", "+0", "\"\"", "\"", "..", "!", "=", "#", "\n", "7:60", "5x", "0s", "й", "\u{0}"]);
    words
}

#[test]
fn a_document_with_words_dropped_doubled_and_replaced_is_compiled_or_refused_inside_its_text() {
    let mut rng = Rng(0x5EED_0001);
    let words = words();
    let documents: Vec<&str> = EVERY_KIND.split("\n\n").filter(|part| part.starts_with("rule")).collect();
    let mut compiled = 0;
    for _ in 0..SPLICED {
        let mut text: Vec<&str> = documents[rng.below(documents.len())].split_inclusive([' ', '(', ')', ',', '.']).collect();
        for _ in 0..=rng.below(3) {
            let at = rng.below(text.len());
            match rng.below(3) {
                0 => drop(text.remove(at)),
                1 => text.insert(at, text[at]),
                _ => text[at] = words[rng.below(words.len())],
            }
        }
        compiled += usize::from(judged(&text.concat()).is_some());
    }
    assert!(compiled > 0 && compiled < SPLICED, "both verdicts were seen: {compiled}");
}

#[test]
fn a_soup_of_the_language_s_own_words_never_panics() {
    let mut rng = Rng(0x5EED_0002);
    let words = words();
    for _ in 0..SOUPS {
        let count = 1 + rng.below(LONGEST_SOUP);
        let soup: Vec<&str> = (0..count).map(|_| words[rng.below(words.len())]).collect();
        let soup = soup.join(" ");
        judged(&soup);
        judged(&format!("rule \"r\" {{ when http trigger do {soup} }}"));
        judged(&format!("rule \"r\" {{ when {soup} do log(\"x\") }}"));
        judged(&format!("rule \"r\" {{ when http trigger if {soup} do log(\"x\") }}"));
    }
}

#[test]
fn arbitrary_characters_never_panic() {
    let mut rng = Rng(0x5EED_0003);
    for _ in 0..NOISES {
        let noise: String = (0..rng.below(60))
            .filter_map(|_| {
                let top = [0x80, 0x500, 0x1_1000][rng.below(3)];
                char::from_u32(rng.below(top) as u32)
            })
            .collect();
        judged(&noise);
        judged(&format!("rule \"r\" {{ when http trigger do {noise}"));
    }
}
