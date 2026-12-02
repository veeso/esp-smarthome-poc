//! The spoken phrasings that start and cancel a timer.

use super::duration::{TimerDuration, split_words};

/// A spoken request to start or cancel a timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCommand {
    /// Start a timer of this length.
    Start(TimerDuration),
    /// Cancel a running timer of this length.
    Cancel(TimerDuration),
}

impl TimerCommand {
    /// Reads a timer command from a transcript, or returns `None` for anything else.
    ///
    /// The phrasings are “set a timer for five minutes”, “start a five-minute
    /// timer” and “cancel the five-minute timer”. The case, the punctuation and
    /// the word “please” do not matter.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_smarthome::timers::{TimeUnit, TimerCommand, TimerDuration};
    ///
    /// let five = TimerDuration::new(5, TimeUnit::Minute).unwrap();
    /// assert_eq!(TimerCommand::parse("Start a five-minute timer."), Some(TimerCommand::Start(five)));
    /// ```
    #[must_use]
    pub fn parse(transcript: &str) -> Option<Self> {
        let mut words = split_words(transcript)?;
        words.retain(|word| !is(word, "please"));
        let (verb, rest) = words.split_first()?;
        if is(verb, "set") || is(verb, "start") {
            parse_start(rest).map(Self::Start)
        } else if is(verb, "cancel") || is(verb, "stop") {
            parse_cancel(rest).map(Self::Cancel)
        } else {
            None
        }
    }
}

fn is(word: &str, expected: &str) -> bool {
    word.eq_ignore_ascii_case(expected)
}

fn is_article(word: &str) -> bool {
    is(word, "a") || is(word, "an")
}

/// Returns whether `duration` starts with an article, which is part of the phrasing.
fn starts_with_article(duration: &[&str]) -> bool {
    duration.first().is_some_and(|word| is_article(word))
}

/// Reads what follows “set” or “start”.
fn parse_start(words: &[&str]) -> Option<TimerDuration> {
    let untitled = match words {
        [article, rest @ ..] if is_article(article) => rest,
        _ => words,
    };
    if let [timer, for_, duration @ ..] = untitled
        && is(timer, "timer")
        && is(for_, "for")
    {
        return TimerDuration::from_words(duration);
    }
    if let [article, duration @ .., timer] = words
        && is_article(article)
        && is(timer, "timer")
        && !starts_with_article(duration)
    {
        return TimerDuration::from_words(duration);
    }
    None
}

/// Reads what follows “cancel” or “stop”.
fn parse_cancel(words: &[&str]) -> Option<TimerDuration> {
    let rest = match words {
        [determiner, rest @ ..] if is(determiner, "the") || is(determiner, "my") => rest,
        _ => words,
    };
    if let [duration @ .., timer] = rest
        && is(timer, "timer")
        && !starts_with_article(duration)
    {
        return TimerDuration::from_words(duration);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::TimerCommand;
    use crate::timers::{TimeUnit, TimerDuration};

    fn minutes(amount: u8) -> TimerDuration {
        TimerDuration::new(amount, TimeUnit::Minute).unwrap()
    }

    #[test]
    fn should_start_a_timer_from_either_phrasing() {
        for (transcript, duration) in [
            ("set a timer for five minutes", minutes(5)),
            ("Start a five-minute timer.", minutes(5)),
            ("start a timer for two minutes", minutes(2)),
            ("set timer for a minute", minutes(1)),
            ("Set a 10 minute timer, please", minutes(10)),
            ("please start an eleven minute timer", minutes(11)),
            (
                "set a timer for thirty seconds",
                TimerDuration::new(30, TimeUnit::Second).unwrap(),
            ),
        ] {
            assert_eq!(
                TimerCommand::parse(transcript),
                Some(TimerCommand::Start(duration)),
                "{transcript}"
            );
        }
    }

    #[test]
    fn should_cancel_a_timer_by_its_duration() {
        for (transcript, duration) in [
            ("cancel the five-minute timer", minutes(5)),
            ("Cancel the five minute timer.", minutes(5)),
            ("stop the two minute timer", minutes(2)),
            ("cancel my twenty five minute timer please", minutes(25)),
            ("cancel 2 minute timer", minutes(2)),
        ] {
            assert_eq!(
                TimerCommand::parse(transcript),
                Some(TimerCommand::Cancel(duration)),
                "{transcript}"
            );
        }
    }

    #[test]
    fn should_leave_other_transcripts_to_the_agent() {
        for transcript in [
            "turn on the red lamp",
            "set a timer",
            "set a timer for",
            "set a timer for five",
            "set a timer for zero minutes",
            "set a timer for -5 minutes",
            "set a timer for +5 minutes",
            "set a timer for −5 minutes",
            "set a timer for .5 minutes",
            "start a 0.5-minute timer",
            "cancel the .5-minute timer",
            "cancel the -5-minute timer",
            "cancel the 5.5-minute timer",
            "set a timer for five minutes and ten seconds",
            "cancel the timer",
            "cancel the a minute timer",
            "cancel",
            "never mind",
        ] {
            assert_eq!(TimerCommand::parse(transcript), None, "{transcript}");
        }
    }
}
