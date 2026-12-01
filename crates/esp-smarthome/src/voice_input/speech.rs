//! What the speech segmenter hears.

/// A change in the speech that the segmenter follows.
///
/// These are the events of Oído's speech segmenter, `SegmentEvent`, without
/// `Idle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechEvent {
    /// Speech began.
    SpeechStarted,
    /// A burst was too short and got discarded.
    SpeechDropped,
    /// A whole utterance was recorded.
    UtteranceReady,
}
