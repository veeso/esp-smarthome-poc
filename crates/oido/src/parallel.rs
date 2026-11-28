//! Running two pieces of a transcription at once.

/// Runs two jobs at once, such as on the two cores of the ESP32-S3.
///
/// [`Transcriber::with_parallel`](crate::Transcriber::with_parallel) splits
/// the matrix products of a transcription into two jobs and hands them to
/// `join`. The jobs touch disjoint outputs, so they may run at the same time.
///
/// # Examples
///
/// Two threads of the standard library:
///
/// ```
/// use oido::Parallel;
///
/// struct Threads;
///
/// impl Parallel for Threads {
///     fn join(&self, first: &mut (dyn FnMut() + Send), second: &mut (dyn FnMut() + Send)) {
///         std::thread::scope(|scope| {
///             scope.spawn(second);
///             first();
///         });
///     }
/// }
/// ```
pub trait Parallel {
    /// Runs `first` and `second`, possibly at the same time, and returns once
    /// both have returned.
    fn join(&self, first: &mut (dyn FnMut() + Send), second: &mut (dyn FnMut() + Send));
}

/// Runs the jobs one after the other, on the calling core.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sequential;

impl Parallel for Sequential {
    fn join(&self, first: &mut (dyn FnMut() + Send), second: &mut (dyn FnMut() + Send)) {
        first();
        second();
    }
}

/// Splits `rows` rows into two jobs when there are enough for both.
///
/// Returns the rows of the first job, or `None` to keep them together.
pub(crate) const fn split_rows(rows: usize) -> Option<usize> {
    /// Rows below which the hand-over costs more than the second core saves.
    const MIN_ROWS: usize = 8;
    if rows < MIN_ROWS {
        None
    } else {
        Some(rows / 2)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;

    /// Runs the second job on a thread of its own.
    #[derive(Debug)]
    pub(crate) struct Threads;

    impl Parallel for Threads {
        fn join(&self, first: &mut (dyn FnMut() + Send), second: &mut (dyn FnMut() + Send)) {
            std::thread::scope(|scope| {
                scope.spawn(second);
                first();
            });
        }
    }

    #[test]
    fn should_split_only_enough_rows() {
        assert_eq!(split_rows(0), None);
        assert_eq!(split_rows(7), None);
        assert_eq!(split_rows(8), Some(4));
        assert_eq!(split_rows(65), Some(32));
    }

    #[test]
    fn should_run_both_jobs() {
        for parallel in [&Sequential as &dyn Parallel, &Threads] {
            let (mut a, mut b) = (0, 0);
            parallel.join(&mut || a += 1, &mut || b += 2);
            assert_eq!((a, b), (1, 2));
        }
    }
}
