//! The channels that connect the services, each of capacity one.

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use esp_smarthome::protocol::{PlaybackFinished, Request, SpokenReply};

/// From `VoiceInput` to `CommandProcessor`.
pub static REQUESTS: Channel<CriticalSectionRawMutex, Request, 1> = Channel::new();

/// From `CommandProcessor` to `SpeechOutput`.
pub static REPLIES: Channel<CriticalSectionRawMutex, SpokenReply, 1> = Channel::new();

/// From `SpeechOutput` to `VoiceInput`.
pub static FINISHED: Channel<CriticalSectionRawMutex, PlaybackFinished, 1> = Channel::new();
