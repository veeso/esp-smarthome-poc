//! Sequences speech synthesis and the speaker amplifier for one reply.

use alloc::vec::Vec;

use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::channel::Channel;

use crate::protocol::{PlaybackError, PlaybackFinished, SpokenReply};
use crate::services::play_reply;

/// A speech synthesizer and a speaker behind an amplifier.
pub trait AudioOutput {
    /// Synthesizes `text`, returning whether audible samples are ready to play.
    ///
    /// The amplifier is off when this is called.
    fn synthesize(&mut self, text: &str) -> bool;

    /// Wakes the amplifier, returning whether it is on.
    fn enable_amp(&mut self) -> bool;

    /// Plays the synthesized samples, returning whether the last one was heard.
    ///
    /// The amplifier is on when this is called.
    fn play(&mut self) -> impl Future<Output = bool>;

    /// Shuts the amplifier down. It may already be off.
    fn shut_down_amp(&mut self);
}

/// Waits for the next reply, speaks it and reports its completion.
///
/// Exactly one [`PlaybackFinished`] is sent per reply, after the amplifier is
/// shut down. A failed synthesis completes with [`PlaybackError::Synthesis`],
/// and a failure of the amplifier or the speaker with
/// [`PlaybackError::Speaker`]. Silent output counts as a failed synthesis.
pub async fn speak_step<M: RawMutex>(
    replies: &Channel<M, SpokenReply, 1>,
    finished: &Channel<M, PlaybackFinished, 1>,
    audio: &mut impl AudioOutput,
) {
    play_reply(replies, finished, async |text| speak(audio, text).await).await;
}

/// Speaks `text`, and leaves the amplifier shut down.
async fn speak(audio: &mut impl AudioOutput, text: &str) -> Result<(), PlaybackError> {
    let result = if !audio.synthesize(text) {
        Err(PlaybackError::Synthesis)
    } else if !audio.enable_amp() || !audio.play().await {
        Err(PlaybackError::Speaker)
    } else {
        Ok(())
    };
    // Every outcome, even a failed synthesis, ends with the amplifier off.
    audio.shut_down_amp();
    result
}

/// Reuses `pcm` for one reply and returns whether it contains audible speech.
///
/// The synthesizer receives an empty buffer with its allocation retained.
///
/// # Errors
///
/// Forwards a synthesis error. Partial samples are discarded at the start of
/// the next reply.
pub fn prepare_reply<E>(
    pcm: &mut Vec<i16>,
    synthesize: impl FnOnce(&mut Vec<i16>) -> Result<(), E>,
) -> Result<bool, E> {
    pcm.clear();
    synthesize(pcm)?;
    Ok(contains_speech(pcm))
}

/// Returns whether PicoTTS produced audible speech at its normal output level.
///
/// The bundled US English voice produces low-level noise during pauses.
/// A peak above 64 PCM16 units excludes that noise (measured peak of 53).
#[must_use]
pub fn contains_speech(samples: &[i16]) -> bool {
    samples.iter().any(|sample| sample.unsigned_abs() > 64)
}
