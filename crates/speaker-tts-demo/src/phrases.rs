//! What the demo says, and how long it rests between two phrases.

/// The phrases that the demo says, in order.
const PHRASES: [&str; 4] = [
    "Hello. I am your smart home.",
    "The lamp is on.",
    "The lamp is off.",
    "Sorry, I did not understand that.",
];

/// Rest after each phrase, in milliseconds.
const PAUSE_MS: u64 = 3_000;

/// Plays the built-in phrases in order, pausing after each one.
pub async fn play_repeatedly(
    mut play: impl AsyncFnMut(&'static str),
    mut pause: impl AsyncFnMut(u64),
) -> ! {
    loop {
        for phrase in PHRASES {
            play(phrase).await;
            pause(PAUSE_MS).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_pause_after_each_phrase_and_repeat_from_the_start() {
        use std::cell::RefCell;
        use std::future::{Future, pending};
        use std::pin::pin;
        use std::task::{Context, Waker};

        #[derive(Debug, PartialEq)]
        enum Call {
            Play(&'static str),
            Pause(u64),
        }

        let calls = RefCell::new(Vec::new());
        let phrase_count = PHRASES.len() + 1;
        let playback = play_repeatedly(
            async |phrase| {
                let mut calls = calls.borrow_mut();
                assert!(calls.len() < 2 * phrase_count, "missing pause");
                calls.push(Call::Play(phrase));
            },
            async |millis| {
                calls.borrow_mut().push(Call::Pause(millis));
                if calls.borrow().len() >= 2 * phrase_count {
                    pending::<()>().await;
                }
            },
        );
        let mut context = Context::from_waker(Waker::noop());
        assert!(pin!(playback).poll(&mut context).is_pending());

        let expected: Vec<_> = PHRASES
            .into_iter()
            .chain([PHRASES[0]])
            .flat_map(|phrase| [Call::Play(phrase), Call::Pause(3_000)])
            .collect();
        assert_eq!(*calls.borrow(), expected);
    }

    #[test]
    fn should_synthesize_speech_for_every_phrase() {
        let mut engine = picotts::Engine::en_us().expect("voice");
        for phrase in PHRASES {
            let mut pcm = Vec::new();
            engine.synthesize(phrase, &mut pcm).expect(phrase);
            let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 1_000, "{phrase:?}");
            // Each phrase stays under 5 s, so its samples fit in PSRAM easily.
            assert!(pcm.len() < 80_000, "{phrase:?}: {len}", len = pcm.len());
        }
    }
}
