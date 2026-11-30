//! Messages that the three controller services send to each other.
//!
//! `VoiceInput` sends a [`Request`] to `CommandProcessor`, which answers a
//! transcript with a [`SpokenReply`] to `SpeechOutput`, which reports a
//! [`PlaybackFinished`] back to `VoiceInput`. Each message travels over a
//! channel of capacity one, so each service handles one message at a time.

use alloc::string::String;
use core::fmt;

/// A message from `VoiceInput` to `CommandProcessor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// A usable transcript of what the user said.
    ///
    /// It follows the wake phrase or a question.
    Transcript(String),
    /// The user did not answer a question.
    ///
    /// The cause is a timeout, a capture failure, an unusable transcript or a
    /// failed question playback. `CommandProcessor` drops the pending question
    /// and sends no reply.
    Cancel,
}

/// A message from `CommandProcessor` to `SpeechOutput`.
///
/// There is exactly one per [`Request::Transcript`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpokenReply {
    /// What `SpeechOutput` says.
    pub text: String,
    /// What `VoiceInput` does once the reply has been played.
    pub next: Next,
}

impl SpokenReply {
    /// Reports the end of the playback of this reply, with `next` unchanged.
    ///
    /// # Examples
    ///
    /// ```
    /// use esp_smarthome::protocol::{Next, SpokenReply};
    ///
    /// let reply = SpokenReply {
    ///     text: "Which lamp, desk or floor?".into(),
    ///     next: Next::AwaitAnswer,
    /// };
    /// assert_eq!(reply.finished(Ok(())).next, Next::AwaitAnswer);
    /// ```
    #[must_use]
    pub fn finished(&self, result: Result<(), PlaybackError>) -> PlaybackFinished {
        PlaybackFinished {
            result,
            next: self.next,
        }
    }
}

/// What `VoiceInput` does once the reply has been played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The conversation is over: listen for the wake phrase again.
    EndConversation,
    /// The reply was a question: listen for the answer without a wake phrase.
    AwaitAnswer,
}

/// Why `SpeechOutput` could not play a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackError {
    /// The text could not be turned into speech.
    Synthesis,
    /// The speaker did not play the audio.
    Speaker,
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Synthesis => "speech synthesis failed",
            Self::Speaker => "speaker playback failed",
        })
    }
}

impl core::error::Error for PlaybackError {}

/// A message from `SpeechOutput` to `VoiceInput`.
///
/// There is exactly one per [`SpokenReply`], sent after the amplifier is shut
/// down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackFinished {
    /// Whether the reply was played.
    pub result: Result<(), PlaybackError>,
    /// Copied unchanged from the [`SpokenReply`].
    pub next: Next,
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::*;

    #[test]
    fn should_describe_playback_errors() {
        for (error, message) in [
            (PlaybackError::Synthesis, "speech synthesis failed"),
            (PlaybackError::Speaker, "speaker playback failed"),
        ] {
            let error: &dyn core::error::Error = &error;
            assert_eq!(error.to_string(), message);
        }
    }
}
