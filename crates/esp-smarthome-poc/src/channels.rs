//! The channels that connect the services.
//!
//! Every channel holds one message, except [`ANNOUNCEMENTS`], which holds one
//! announcement for each running timer.

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use esp_smarthome::protocol::{
    ANNOUNCEMENT_CAPACITY, Announcement, PlaybackFinished, Request, SpokenReply,
};
use esp_smarthome::timers::{TimerCommand, TimerError};

/// From `VoiceInput` to `CommandProcessor`.
pub static REQUESTS: Channel<CriticalSectionRawMutex, Request, 1> = Channel::new();

/// Replies from `CommandProcessor` and timer announcements from `VoiceInput` to `SpeechOutput`.
pub static REPLIES: Channel<CriticalSectionRawMutex, SpokenReply, 1> = Channel::new();

/// From `SpeechOutput` to `VoiceInput`.
pub static FINISHED: Channel<CriticalSectionRawMutex, PlaybackFinished, 1> = Channel::new();

/// From the timer service to `VoiceInput`.
pub static ANNOUNCEMENTS: Channel<CriticalSectionRawMutex, Announcement, ANNOUNCEMENT_CAPACITY> =
    Channel::new();

/// From the command processor to the timer service.
pub static TIMER_COMMANDS: Channel<CriticalSectionRawMutex, TimerCommand, 1> = Channel::new();

/// From the timer service to the single command processor, after applying each command.
pub static TIMER_OUTCOMES: Channel<CriticalSectionRawMutex, Result<(), TimerError>, 1> =
    Channel::new();
