//! Scripted command processing for the controller.
//!
//! The microphone script lives in [`crate::recognition`].

use alloc::format;
use alloc::string::String;
use core::fmt;

use crate::protocol::{Next, Request, SpokenReply};

/// What to do with a lamp.
#[derive(Clone, Copy, Debug)]
enum Action {
    On,
    Off,
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::On => "on",
            Self::Off => "off",
        })
    }
}

/// A lamp that can be named in a command.
#[derive(Clone, Copy, Debug)]
enum Lamp {
    Desk,
    Floor,
}

impl fmt::Display for Lamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Desk => "Desk",
            Self::Floor => "Floor",
        })
    }
}

/// Understands lamp commands, and asks which lamp when none is named.
///
/// A pending question is cancelled the way esp-agent 0.3 cancels it:
/// [`Request::Cancel`] drops it silently, and a spoken cancel drops it with a
/// reply.
///
/// # Examples
///
/// ```
/// use esp_smarthome::protocol::Request;
/// use esp_smarthome::stand_in::CommandProcessor;
///
/// let mut processor = CommandProcessor::new();
/// let reply = processor.handle(Request::Transcript("turn on the desk lamp".into()));
/// assert_eq!(reply.map(|reply| reply.text), Some("Desk lamp turned on".into()));
/// ```
#[derive(Debug, Default)]
pub struct CommandProcessor {
    /// The action of the question that waits for an answer.
    pending: Option<Action>,
}

impl CommandProcessor {
    /// Creates a processor with no pending question.
    #[must_use]
    pub const fn new() -> Self {
        Self { pending: None }
    }

    /// Handles `request`, and returns the reply to speak, if any.
    ///
    /// A [`Request::Transcript`] always gets one reply, and a
    /// [`Request::Cancel`] gets none.
    pub fn handle(&mut self, request: Request) -> Option<SpokenReply> {
        // Every request either answers or drops the pending question.
        let pending = self.pending.take();
        let Request::Transcript(mut text) = request else {
            return None;
        };
        text.make_ascii_lowercase();

        let text = text.trim().trim_end_matches(['.', '!', '?']);
        if let Some(action) = pending {
            return Some(match text {
                "desk" | "desk lamp" | "the desk lamp" | "the desk one" => {
                    switched(Lamp::Desk, action)
                }
                "floor" | "floor lamp" | "the floor lamp" | "the floor one" => {
                    switched(Lamp::Floor, action)
                }
                "never mind" | "cancel" => closing("Cancelled"),
                _ => closing("Unknown command"),
            });
        }

        let (action, device) = if let Some(device) = text.strip_prefix("turn on the ") {
            (Action::On, device)
        } else if let Some(device) = text.strip_prefix("turn off the ") {
            (Action::Off, device)
        } else {
            return Some(closing("Unknown command"));
        };
        Some(match device {
            "desk lamp" => switched(Lamp::Desk, action),
            "floor lamp" => switched(Lamp::Floor, action),
            "lamp" => {
                self.pending = Some(action);
                SpokenReply {
                    text: "Which lamp, desk or floor?".into(),
                    next: Next::AwaitAnswer,
                }
            }
            _ => closing("Unknown command"),
        })
    }
}

/// The reply that confirms a switched lamp.
fn switched(lamp: Lamp, action: Action) -> SpokenReply {
    closing(format!("{lamp} lamp turned {action}"))
}

/// A reply that ends the conversation.
fn closing(text: impl Into<String>) -> SpokenReply {
    SpokenReply {
        text: text.into(),
        next: Next::EndConversation,
    }
}
