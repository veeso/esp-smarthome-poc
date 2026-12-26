//! Spoken durations of timers, such as “five minutes” or “twenty-five-minute”.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::str::FromStr;

use crate::protocol::Announcement;

/// The number words from one to nine.
const ONES: [&str; 9] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// The number words from ten to nineteen.
const TEENS: [&str; 10] = [
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

/// The number words for the tens from twenty to ninety.
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// The unit words, in the singular and in the plural.
const UNIT_WORDS: [&str; 6] = ["second", "seconds", "minute", "minutes", "hour", "hours"];

/// Number words that mark an unsupported duration, even when it contains a valid amount.
const UNSUPPORTED_AMOUNTS: &[&str] = &[
    "zero", "point", "minus", "negative", "plus", "positive", "half", "quarter", "hundred",
    "thousand",
];

/// The unit of a timer duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    /// Seconds.
    Second,
    /// Minutes.
    Minute,
    /// Hours.
    Hour,
}

impl TimeUnit {
    /// Reads a unit word, in the singular or the plural.
    fn from_word(word: &str) -> Option<Self> {
        [
            ("second", Self::Second),
            ("minute", Self::Minute),
            ("hour", Self::Hour),
        ]
        .into_iter()
        .find(|(name, _)| {
            word.eq_ignore_ascii_case(name)
                || word
                    .strip_suffix(['s', 'S'])
                    .is_some_and(|singular| singular.eq_ignore_ascii_case(name))
        })
        .map(|(_, unit)| unit)
    }

    /// Returns the singular name of the unit.
    const fn name(self) -> &'static str {
        match self {
            Self::Second => "second",
            Self::Minute => "minute",
            Self::Hour => "hour",
        }
    }

    /// Returns the length of the unit in milliseconds.
    const fn millis(self) -> u64 {
        match self {
            Self::Second => 1_000,
            Self::Minute => 60_000,
            Self::Hour => 3_600_000,
        }
    }
}

/// How long a timer runs: an amount from 1 to 99 of one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerDuration {
    amount: u8,
    unit: TimeUnit,
}

impl TimerDuration {
    /// Creates a duration of `amount` times `unit`.
    ///
    /// Returns `None` unless `amount` is from 1 to 99.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_smarthome::timers::{TimeUnit, TimerDuration};
    ///
    /// assert!(TimerDuration::new(5, TimeUnit::Minute).is_some());
    /// assert!(TimerDuration::new(0, TimeUnit::Minute).is_none());
    /// assert!(TimerDuration::new(100, TimeUnit::Minute).is_none());
    /// ```
    #[must_use]
    pub const fn new(amount: u8, unit: TimeUnit) -> Option<Self> {
        if amount >= 1 && amount <= 99 {
            Some(Self { amount, unit })
        } else {
            None
        }
    }

    /// Reads a duration such as “five minutes”, “a minute” or “25 seconds”.
    ///
    /// Hyphens separate words, so “five-minute” reads like “five minute”. The
    /// words must hold the duration and nothing else.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_smarthome::timers::{TimeUnit, TimerDuration};
    ///
    /// assert_eq!(TimerDuration::parse("five minutes"), TimerDuration::new(5, TimeUnit::Minute));
    /// ```
    #[must_use]
    pub fn parse(words: &str) -> Option<Self> {
        Self::from_words(&split_words(words)?)
    }

    /// Reads a duration from words that are already split.
    fn from_words(words: &[&str]) -> Option<Self> {
        let [amount @ .., unit] = words else {
            return None;
        };
        let amount = read_amount(amount)?;
        Self::new(amount, TimeUnit::from_word(unit)?)
    }

    /// Visits every word that a spoken duration is made of.
    ///
    /// esp-agent corrects misheard words toward them.
    pub(crate) fn visit_words(visit: &mut dyn FnMut(&str)) {
        ONES.iter()
            .chain(&TEENS)
            .chain(&TENS)
            .chain(&UNIT_WORDS)
            .for_each(|word| visit(word));
    }

    /// Checks the entire amount when esp-agent has extracted a shorter field.
    ///
    /// For example, “zero point five minutes” contains the valid field “five
    /// minutes”. Parse all words from the first to the last amount word together.
    pub(crate) fn is_whole_amount_of(self, line: &str, transcript: &str) -> bool {
        // Word correction can drop the sign on a spelled-out amount.
        if line != transcript && !valid_amount_punctuation(transcript) {
            return false;
        }
        let Some(words) = split_words(line) else {
            return false;
        };
        let mut amounts = words
            .iter()
            .enumerate()
            .filter(|(_, word)| is_amount_word(word));
        let Some((first, _)) = amounts.next() else {
            return self.amount == 1;
        };
        let last = amounts.next_back().map_or(first, |(last, _)| last);
        read_amount(&words[first..=last]) == Some(self.amount)
    }

    /// Returns the length of the timer in milliseconds.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.amount as u64 * self.unit.millis()
    }

    /// Words the duration with hyphens, such as `five-minute`.
    #[must_use]
    pub fn spoken(self) -> String {
        let amount = usize::from(self.amount);
        let unit = self.unit.name();
        match amount {
            1..=9 => format!("{ones}-{unit}", ones = ONES[amount - 1]),
            10..=19 => format!("{teen}-{unit}", teen = TEENS[amount - 10]),
            _ => {
                let tens = TENS[amount / 10 - 2];
                match amount % 10 {
                    0 => format!("{tens}-{unit}"),
                    ones => format!("{tens}-{ones}-{unit}", ones = ONES[ones - 1]),
                }
            }
        }
    }

    /// Words the announcement that a timer of this length has run out.
    #[must_use]
    pub fn elapsed_announcement(self) -> Announcement {
        Announcement {
            text: format!("Your {spoken} timer has elapsed", spoken = self.spoken()),
        }
    }
}

impl FromStr for TimerDuration {
    type Err = ();

    /// Reads a duration as [`TimerDuration::parse`] does, also with the leading “for” or
    /// the trailing “please” of an answer.
    ///
    /// esp-agent reads the duration of a command and the answer to a question with this
    /// one conversion, so a command can hold the same words: “set a timer for for five
    /// minutes” starts a five-minute timer.
    fn from_str(words: &str) -> Result<Self, Self::Err> {
        let words = match words.split_at_checked("for ".len()) {
            Some((start, rest)) if start.eq_ignore_ascii_case("for ") => rest,
            _ => words,
        };
        // esp-agent writes the “please” that it corrects a misheard word to in lowercase.
        let words = words.strip_suffix(" please").unwrap_or(words);
        Self::parse(words).ok_or(())
    }
}

/// Returns whether `word` says how many units a duration has.
fn is_amount_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
        || word
            .get(word.len().saturating_sub("illion".len())..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("illion"))
        || [&ONES[..], &TEENS, &TENS, UNSUPPORTED_AMOUNTS]
            .iter()
            .any(|names| position(names, word).is_some())
}

/// Splits the transcript without turning a signed or fractional number into an integer.
fn split_words(text: &str) -> Option<Vec<&str>> {
    valid_amount_punctuation(text).then(|| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect()
    })
}

/// Checks the punctuation that distinguishes signed or fractional amounts.
pub(crate) fn valid_amount_punctuation(text: &str) -> bool {
    let mut characters = text.chars().peekable();
    let mut previous = ' ';
    while let Some(character) = characters.next() {
        let next = characters.peek().copied().unwrap_or(' ');
        let invalid = match character {
            '-' => !(previous.is_ascii_alphanumeric() && next.is_ascii_alphabetic()),
            '.' => previous.is_ascii_digit() || next.is_ascii_digit(),
            ',' => next.is_ascii_digit(),
            '+' | '−' | '/' | '⁄' => true,
            other => other.is_numeric() && !other.is_ascii_digit(),
        };
        if invalid {
            return false;
        }
        previous = character;
    }
    true
}

/// Returns the position of `word` in `names`, ignoring case.
fn position(names: &[&str], word: &str) -> Option<usize> {
    names
        .iter()
        .position(|name| word.eq_ignore_ascii_case(name))
}

/// Reads the amount words of a duration, from 1 to 99 as digits or number words.
fn read_amount(words: &[&str]) -> Option<u8> {
    match words {
        [word] => {
            if word.eq_ignore_ascii_case("a") || word.eq_ignore_ascii_case("an") {
                Some(1)
            } else if let Ok(amount) = word.parse() {
                Some(amount)
            } else if let Some(index) = position(&ONES, word) {
                u8::try_from(index + 1).ok()
            } else if let Some(index) = position(&TEENS, word) {
                u8::try_from(index + 10).ok()
            } else {
                position(&TENS, word).and_then(|index| u8::try_from(index * 10 + 20).ok())
            }
        }
        [tens, ones] => {
            let tens = position(&TENS, tens)?;
            let ones = position(&ONES, ones)?;
            u8::try_from((tens + 2) * 10 + ones + 1).ok()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{TimeUnit, TimerDuration};

    #[test]
    fn should_parse_spoken_and_written_amounts() {
        for (words, amount, unit) in [
            ("five minutes", 5, TimeUnit::Minute),
            ("Five-minute", 5, TimeUnit::Minute),
            ("one minute", 1, TimeUnit::Minute),
            ("a minute", 1, TimeUnit::Minute),
            ("an hour", 1, TimeUnit::Hour),
            ("thirteen seconds", 13, TimeUnit::Second),
            ("forty seconds", 40, TimeUnit::Second),
            ("twenty five minutes", 25, TimeUnit::Minute),
            ("twenty-five-minute", 25, TimeUnit::Minute),
            ("ninety nine hours", 99, TimeUnit::Hour),
            ("2 minutes", 2, TimeUnit::Minute),
            ("99 second", 99, TimeUnit::Second),
        ] {
            let expected = TimerDuration::new(amount, unit).unwrap();
            assert_eq!(TimerDuration::parse(words), Some(expected), "{words}");
        }
    }

    #[test]
    fn should_reject_amounts_and_units_it_cannot_time() {
        for words in [
            "",
            "zero minutes",
            "0 minutes",
            "100 minutes",
            "one hundred minutes",
            "five",
            "minutes",
            "five days",
            "-5 minutes",
            "+ 5 minutes",
            "-five minutes",
            ".5 minutes",
            "5. minutes",
            "1½ minutes",
            "½5 minutes",
            "five five minutes",
            "twenty ten minutes",
            "twenty minutes five",
            "five and a half minutes",
            "five minutes timer",
        ] {
            assert_eq!(TimerDuration::parse(words), None, "{words}");
        }
    }

    #[test]
    fn should_time_and_word_each_unit() {
        for (amount, unit, millis, spoken) in [
            (30, TimeUnit::Second, 30_000, "thirty-second"),
            (13, TimeUnit::Second, 13_000, "thirteen-second"),
            (5, TimeUnit::Minute, 300_000, "five-minute"),
            (25, TimeUnit::Minute, 1_500_000, "twenty-five-minute"),
            (1, TimeUnit::Hour, 3_600_000, "one-hour"),
            (99, TimeUnit::Hour, 356_400_000, "ninety-nine-hour"),
        ] {
            let duration = TimerDuration::new(amount, unit).unwrap();
            assert_eq!(duration.as_millis(), millis, "{spoken}");
            assert_eq!(duration.spoken(), spoken);
        }
    }
}
