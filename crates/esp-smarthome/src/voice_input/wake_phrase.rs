//! Recognizes the wake phrase in a transcript.
//!
//! The speech model does not always spell the phrase right, so close
//! spellings count as well.

/// The phrase that wakes the controller.
pub const WAKE_PHRASE: &str = "smart home";

/// The letters of [`WAKE_PHRASE`], without the space.
const TARGET: &[u8] = b"smarthome";

/// Letter edits by which adjacent words may differ from [`TARGET`].
const MAX_EDITS: usize = 2;

/// Longest candidate within [`MAX_EDITS`] of [`TARGET`], in letters.
const MAX_LETTERS: usize = TARGET.len() + MAX_EDITS;

/// Adjacent words that are joined into a candidate, as in “smar at home”.
const MAX_WORDS: usize = 3;

/// Words of the phrase that wake the controller on their own in a short transcript.
const KEYWORDS: [&[u8]; 2] = [b"smart", b"home"];

/// Most words a transcript may have for a single keyword to wake the controller.
const MAX_SHORT_WORDS: usize = 4;

/// Tells whether `transcript` contains the wake phrase.
///
/// A transcript of at most four words matches when one of them is `smart` or
/// `home`, as in “it's mark home”, because the model often mangles only one
/// half of the phrase.
///
/// Otherwise, a single word must be `smarthome`. Two or three adjacent words,
/// joined, may differ from it by up to two letter edits, as in “smart ham” or
/// “sm at home”. A single word gets no such leeway, so that words such as
/// “smartphone” do not wake the controller.
///
/// # Examples
///
/// ```
/// use esp_smarthome::voice_input::wake_phrase::is_wake_phrase;
///
/// assert!(is_wake_phrase("Smart home."));
/// assert!(!is_wake_phrase("smartphone"));
/// ```
#[must_use]
pub fn is_wake_phrase(transcript: &str) -> bool {
    let words = || {
        transcript
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|word| !word.is_empty())
    };
    if words().count() <= MAX_SHORT_WORDS
        && words().any(|word| {
            KEYWORDS
                .iter()
                .any(|keyword| word.as_bytes().eq_ignore_ascii_case(keyword))
        })
    {
        return true;
    }

    // The words before the current one, the nearest first; empty when absent.
    let mut previous = [Word::EMPTY; MAX_WORDS - 1];
    for word in words() {
        let Some(word) = Word::new(word) else {
            // A word too long to be part of a match separates its neighbors.
            previous = [Word::EMPTY; MAX_WORDS - 1];
            continue;
        };
        if word.letters() == TARGET || matches_joined(&previous, word) {
            return true;
        }
        previous.rotate_right(1);
        previous[0] = word;
    }
    false
}

/// Tells whether `word`, joined to the words before it, is close to [`TARGET`].
fn matches_joined(previous: &[Word], word: Word) -> bool {
    let mut joined = word;
    for earlier in previous {
        if earlier.len == 0 {
            return false;
        }
        let Some(longer) = earlier.join(&joined) else {
            return false;
        };
        if levenshtein(longer.letters(), TARGET) <= MAX_EDITS {
            return true;
        }
        joined = longer;
    }
    false
}

/// A lowercase word, or joined words, of at most [`MAX_LETTERS`] letters.
#[derive(Clone, Copy)]
struct Word {
    buffer: [u8; MAX_LETTERS],
    len: usize,
}

impl Word {
    /// No word, which marks a missing neighbor.
    const EMPTY: Self = Self {
        buffer: [0; MAX_LETTERS],
        len: 0,
    };

    /// Lowercases `word`, which holds ASCII letters only, if it is short enough.
    fn new(word: &str) -> Option<Self> {
        let mut lowercase = Self {
            buffer: [0; MAX_LETTERS],
            len: word.len(),
        };
        lowercase
            .buffer
            .get_mut(..word.len())?
            .iter_mut()
            .zip(word.bytes())
            .for_each(|(to, from)| *to = from.to_ascii_lowercase());
        Some(lowercase)
    }

    /// This word followed by `next`, if both fit together.
    fn join(&self, next: &Self) -> Option<Self> {
        let mut joined = *self;
        joined.len = self.len + next.len;
        joined
            .buffer
            .get_mut(self.len..joined.len)?
            .copy_from_slice(next.letters());
        Some(joined)
    }

    fn letters(&self) -> &[u8] {
        &self.buffer[..self.len]
    }
}

/// Edit distance of two words of at most [`MAX_LETTERS`] letters.
fn levenshtein(a: &[u8], b: &[u8]) -> usize {
    // No distance exceeds the 11 letters of the longer word, so bytes hold it.
    let mut previous = [0u8; MAX_LETTERS + 1];
    for (distance, j) in previous.iter_mut().zip(0..) {
        *distance = j;
    }
    let mut current = previous;
    for (&x, row) in a.iter().zip(1..) {
        current[0] = row;
        for (j, &y) in b.iter().enumerate() {
            let substitution = previous[j] + u8::from(x != y);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        previous = current;
    }
    usize::from(previous[b.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_match_smart_home_and_close_transcripts() {
        for t in [
            "smart home",
            "Smart home.",
            "SMART HOME!",
            "smarthome",
            "smart homes",
            "hey smart home",
            "smart home turn on the lamp",
            "smart, home",
            // Transcripts of “smart home” that the bundled model produced for
            // synthetic voices, clean and over the noise of a real microphone.
            "smart ham",
            "smart he",
            "smar at home",
            "sm at home",
            "It's mark home",
            // A short transcript that holds either word.
            "smart",
            "home",
            "Home.",
            "at home",
            "go home",
            "smart watch",
            "the smart thing",
            "it is my home",
        ] {
            assert!(is_wake_phrase(t), "{t:?} should match");
        }
    }

    #[test]
    fn should_reject_other_transcripts() {
        for t in [
            "",
            "   ",
            "hello",
            "turn on the lamp",
            "smartphone",
            "homes",
            "some time",
            "smart and the home too",
            "please turn the lamp on when I get home",
            "smarthomesmarthome",
            "so smart supercalifragilisticexpialidocious home now",
            "家",
        ] {
            assert!(!is_wake_phrase(t), "{t:?} should not match");
        }
    }

    #[test]
    fn should_measure_edit_distance() {
        assert_eq!(levenshtein(b"smarthome", TARGET), 0);
        assert_eq!(levenshtein(b"smartham", TARGET), 2);
        assert_eq!(levenshtein(b"smarathome", TARGET), 1);
        assert_eq!(levenshtein(b"", TARGET), TARGET.len());
    }
}
