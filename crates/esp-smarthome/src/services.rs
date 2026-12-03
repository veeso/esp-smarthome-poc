//! Channel operations shared by the controller tasks and host tests.

use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::channel::Channel;

use crate::protocol::{PlaybackError, PlaybackFinished, Request, SpokenReply};
use crate::voice_input::{Event, Listen, VoiceInput};

/// Handles the next input event, polling recognition only while listening.
///
/// Returns false when `recognize` has no more events.
pub async fn input_step<'a, M: RawMutex>(
    input: &mut VoiceInput,
    requests: &Channel<M, Request, 1>,
    finished: &Channel<M, PlaybackFinished, 1>,
    recognize: impl AsyncFnOnce() -> Option<Event<'a>>,
) -> bool {
    let event = if input.state().listen() == Listen::Nothing {
        Event::PlaybackFinished(finished.receive().await)
    } else if let Some(event) = recognize().await {
        event
    } else {
        return false;
    };
    if let Some(request) = input.on_event(event) {
        requests.send(request).await;
    }
    true
}

/// Processes the next request, forwarding a reply for each transcript.
pub async fn process_request<M: RawMutex>(
    requests: &Channel<M, Request, 1>,
    replies: &Channel<M, SpokenReply, 1>,
    handle: impl AsyncFnOnce(Request) -> Option<SpokenReply>,
) {
    let request = requests.receive().await;
    if let Some(reply) = handle(request).await {
        replies.send(reply).await;
    }
}

/// Plays the next reply and sends its completion after playback finishes.
pub async fn play_reply<M: RawMutex>(
    replies: &Channel<M, SpokenReply, 1>,
    finished: &Channel<M, PlaybackFinished, 1>,
    playback: impl AsyncFnOnce(&str) -> Result<(), PlaybackError>,
) {
    let reply = replies.receive().await;
    let result = playback(&reply.text).await;
    finished.send(reply.finished(result)).await;
}
