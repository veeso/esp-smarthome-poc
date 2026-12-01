//! `no_std` bindings to the SVOX PicoTTS text-to-speech engine.
//!
//! The build script compiles the PicoTTS C core from the
//! `third_party/esp-picotts` submodule. Voices are loaded from memory, so the
//! crate needs neither a file system nor a C library for its resources.
//!
//! An [`Engine`] owns [`MEMORY_BYTES`] of heap memory and produces 16-bit mono
//! samples at [`SAMPLE_RATE_HZ`]. The [`en_us`] module bundles a US English
//! voice.
//!
//! ```
//! use picotts::Engine;
//!
//! let engine = Engine::en_us()?;
//! # drop(engine);
//! # Ok::<(), picotts::Error>(())
//! ```

#![no_std]

extern crate alloc;

pub mod en_us;
mod ffi;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::{CStr, c_char, c_void};
use core::{fmt, ptr};

/// Sample rate of the speech that PicoTTS produces.
pub const SAMPLE_RATE_HZ: u32 = 16_000;

/// Size of the memory that an [`Engine`] gives to PicoTTS.
///
/// This is the `PICO_MEM_SIZE` of esp-picotts, which holds one engine with a
/// text analysis and a signal generation resource.
pub const MEMORY_BYTES: usize = 1_100_000;

/// [`MEMORY_BYTES`] as the C API takes it.
const MEMORY_SIZE: u32 = {
    assert!(MEMORY_BYTES.is_multiple_of(8) && MEMORY_BYTES <= u32::MAX as usize);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "asserted to fit just above"
    )]
    let size = MEMORY_BYTES as u32;
    size
};

/// Samples read from the engine per step, the buffer size of esp-picotts.
///
/// One step returns at most one signal frame, which is smaller than this.
const STEP_SAMPLES: usize = 128;

/// Size in bytes of [`STEP_SAMPLES`], as the C API takes it.
const STEP_BYTES: i16 = {
    assert!(STEP_SAMPLES * size_of::<i16>() <= i16::MAX as usize);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "asserted to fit just above"
    )]
    let size = (STEP_SAMPLES * size_of::<i16>()) as i16;
    size
};

/// Name of the voice definition that groups the two resources of an engine.
const VOICE: &CStr = c"PicoVoice";

/// Wrapper that aligns its contents to 4 bytes, as PicoTTS resources require.
///
/// Wrap embedded resources with it, then pass the inner slice to
/// [`Engine::new`]:
///
/// ```
/// static VOICE: &picotts::Aligned<[u8]> = &picotts::Aligned(*b"resource bytes");
///
/// assert_eq!(VOICE.0.as_ptr().addr() % 4, 0);
/// ```
#[derive(Debug)]
#[repr(C, align(4))]
pub struct Aligned<T: ?Sized>(pub T);

/// Failure of PicoTTS or of its input.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A resource does not start at a multiple of 4 bytes.
    Misaligned,
    /// The text cannot be passed to the engine.
    InvalidText,
    /// The output has insufficient room for the synthesized samples.
    OutputFull,
    /// PicoTTS returned this status code, which is negative for errors and
    /// positive for warnings.
    Status(i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Misaligned => f.write_str("a PicoTTS resource is not aligned to 4 bytes"),
            Self::InvalidText => f.write_str("the text cannot be passed to PicoTTS"),
            Self::OutputFull => f.write_str("the speech does not fit in the sample buffer"),
            Self::Status(code) => write!(f, "PicoTTS failed with status {code}"),
        }
    }
}

impl core::error::Error for Error {}

/// PicoTTS engine with a loaded voice.
///
/// The engine owns the memory of a whole PicoTTS system, so each `Engine` is
/// independent of the others.
///
/// # Examples
///
/// ```
/// use picotts::Engine;
///
/// let mut engine = Engine::en_us()?;
/// let mut samples = Vec::new();
/// engine.synthesize("Hello.", &mut samples)?;
/// assert!(!samples.is_empty());
/// # Ok::<(), picotts::Error>(())
/// ```
pub struct Engine {
    /// Memory of the PicoTTS system, as `u64` to satisfy its 8-byte alignment.
    memory: Box<[u64]>,
    /// System handle, or null before `pico_initialize` succeeds.
    system: ffi::System,
    /// Text analysis and signal generation resources, null until loaded.
    resources: [ffi::Resource; 2],
    /// Engine handle, or null before `pico_newEngine` succeeds.
    handle: ffi::Engine,
}

impl Engine {
    /// Creates an engine that speaks with the bundled US English voice.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Status`] if PicoTTS fails to set up the engine.
    ///
    /// # Examples
    ///
    /// ```
    /// use picotts::Engine;
    ///
    /// let engine = Engine::en_us()?;
    /// # drop(engine);
    /// # Ok::<(), picotts::Error>(())
    /// ```
    pub fn en_us() -> Result<Self, Error> {
        // SAFETY: both resources are the unmodified lingware files of the
        // esp-picotts submodule, which make up one voice.
        unsafe { Self::new(&en_us::TEXT_ANALYSIS.0, &en_us::SIGNAL_GENERATION.0) }
    }

    /// Creates an engine that speaks with the given voice resources.
    ///
    /// Both resources stay borrowed by the engine for its whole life. Prefer
    /// [`Engine::en_us`], which loads the bundled voice safely.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Misaligned`] if a resource does not start at a
    /// multiple of 4 bytes. Returns [`Error::Status`] if the loader rejects a
    /// resource: it is shorter than its outer header and declared data
    /// length, lacks the SVOX marker, has a header that is too long, has an
    /// empty data area, or has a data area that does not start at a multiple
    /// of 4 bytes. Returns [`Error::Status`] as well if PicoTTS fails to build
    /// a voice from the resources.
    ///
    /// # Safety
    ///
    /// Both resources must be genuine PicoTTS lingware, a text analysis and
    /// a signal generation resource. The loader checks only the outer header
    /// and the declared data length; PicoTTS trusts the contents, such as the
    /// count, offsets and sizes of the knowledge bases, and reads out of
    /// bounds for a crafted resource.
    ///
    /// # Examples
    ///
    /// ```
    /// use picotts::{Engine, en_us};
    ///
    /// // SAFETY: the bundled resources are genuine PicoTTS lingware.
    /// let engine = unsafe { Engine::new(&en_us::TEXT_ANALYSIS.0, &en_us::SIGNAL_GENERATION.0) }?;
    /// # drop(engine);
    /// # Ok::<(), picotts::Error>(())
    /// ```
    pub unsafe fn new(
        text_analysis: &'static [u8],
        signal_generation: &'static [u8],
    ) -> Result<Self, Error> {
        if !is_aligned(text_analysis) || !is_aligned(signal_generation) {
            return Err(Error::Misaligned);
        }

        // Any error below drops `this`, which releases what was created.
        let mut this = Self {
            memory: vec![0_u64; MEMORY_BYTES / 8].into_boxed_slice(),
            system: ptr::null_mut(),
            resources: [ptr::null_mut(); 2],
            handle: ptr::null_mut(),
        };
        // SAFETY: `memory` is a live heap block of `MEMORY_SIZE` bytes that
        // `this` owns, and keeps at the same address, until `drop` has
        // terminated the system.
        check(unsafe {
            ffi::pico_initialize(
                this.memory.as_mut_ptr().cast(),
                MEMORY_SIZE,
                &raw mut this.system,
            )
        })?;

        for (slot, resource) in [text_analysis, signal_generation].into_iter().enumerate() {
            // Passing fewer bytes than the slice holds is safe, so the length
            // saturates.
            let size = u32::try_from(resource.len()).unwrap_or(u32::MAX);
            // SAFETY: `system` is initialized, and `resource` is 4-byte
            // aligned, `'static`, and at least `size` bytes long. The loader
            // reads only within `size` until the outer header checks pass,
            // and the caller guarantees that the contents are lingware.
            check(unsafe {
                ffi::picotts_load_resource(
                    this.system,
                    resource.as_ptr(),
                    size,
                    &raw mut this.resources[slot],
                )
            })?;
        }

        // SAFETY: `system` is initialized and `VOICE` is NUL-terminated.
        check(unsafe { ffi::pico_createVoiceDefinition(this.system, VOICE.as_ptr().cast()) })?;
        for resource in this.resources {
            let mut name: [c_char; ffi::RETSTRING_SIZE] = [0; ffi::RETSTRING_SIZE];
            // SAFETY: `resource` was loaded into `system`, and `name` has the
            // `pico_Retstring` size that the call writes at most.
            check(unsafe { ffi::pico_getResourceName(this.system, resource, name.as_mut_ptr()) })?;
            // SAFETY: `system` is initialized, `VOICE` is NUL-terminated, and
            // PicoTTS terminated `name` with NUL.
            check(unsafe {
                ffi::pico_addResourceToVoiceDefinition(
                    this.system,
                    VOICE.as_ptr().cast(),
                    name.as_ptr().cast(),
                )
            })?;
        }

        // SAFETY: `system` is initialized and `VOICE` names a voice
        // definition with both resources.
        check(unsafe {
            ffi::pico_newEngine(this.system, VOICE.as_ptr().cast(), &raw mut this.handle)
        })?;
        Ok(this)
    }

    /// Speaks `text` and appends the samples to `out`.
    ///
    /// The samples are 16-bit mono at [`SAMPLE_RATE_HZ`]. The whole text is
    /// spoken before the call returns, even if it does not end a sentence.
    ///
    /// Every call starts from a fresh engine state, so the same text gives the
    /// same samples.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidText`] if `text` contains a NUL byte, leaving
    /// `out` untouched. Returns [`Error::Status`] if PicoTTS fails; the engine
    /// stays usable, and `out` may hold part of the speech. Returns
    /// [`Error::OutputFull`] if the output allocation fails.
    pub fn synthesize(&mut self, text: &str, out: &mut Vec<i16>) -> Result<(), Error> {
        if text.contains('\0') {
            return Err(Error::InvalidText);
        }
        // The engine carries signal generation state over to the next text,
        // and a failure leaves it unusable. A full reset clears both.
        // SAFETY: `handle` is the live engine of `system`.
        check(unsafe { ffi::pico_resetEngine(self.handle, ffi::PICO_RESET_FULL) })?;
        // The final NUL makes the engine speak the text that it still buffers.
        [text.as_bytes(), b"\0"]
            .into_iter()
            .try_for_each(|input| self.speak(input, out))
    }

    /// Feeds all of `input` to the engine and appends the samples to `out`
    /// until the engine is idle.
    fn speak(&mut self, mut input: &[u8], out: &mut Vec<i16>) -> Result<(), Error> {
        loop {
            if !input.is_empty() {
                // The input buffer of the engine is small, so a call may take
                // only part of the text, or none of it.
                let put = self.put_text(input)?;
                input = &input[put..];
            }
            self.drain(out)?;
            if input.is_empty() {
                return Ok(());
            }
        }
    }

    /// Copies the start of `text` into the engine and returns the bytes taken.
    fn put_text(&mut self, text: &[u8]) -> Result<usize, Error> {
        let size = i16::try_from(text.len()).unwrap_or(i16::MAX);
        let mut put = 0_i16;
        // SAFETY: `handle` is the live engine of `system`, `text` is at least
        // `size` bytes long, and `put` is writable. PicoTTS copies the bytes
        // and keeps no pointer to `text`.
        check(unsafe { ffi::pico_putTextUtf8(self.handle, text.as_ptr(), size, &raw mut put) })?;
        Ok(usize::try_from(put).expect("PicoTTS takes a non-negative number of bytes"))
    }

    /// Runs the engine until it is idle and appends the samples to `out`.
    fn drain(&mut self, out: &mut Vec<i16>) -> Result<(), Error> {
        loop {
            let mut samples = [0_i16; STEP_SAMPLES];
            let mut received = 0_i16;
            let mut data_type = 0_i16;
            // SAFETY: `handle` is the live engine of `system`, `samples` has
            // `STEP_BYTES` writable bytes, and the two other pointers are
            // writable.
            let status = unsafe {
                ffi::pico_getData(
                    self.handle,
                    samples.as_mut_ptr().cast::<c_void>(),
                    STEP_BYTES,
                    &raw mut received,
                    &raw mut data_type,
                )
            };
            match status {
                ffi::PICO_STEP_IDLE => return Ok(()),
                ffi::PICO_STEP_BUSY => {
                    // The only data type of PicoTTS is 16-bit PCM in the byte
                    // order of the target.
                    let bytes = usize::try_from(received)
                        .expect("PicoTTS returns a non-negative number of bytes");
                    let frame = &samples[..bytes / size_of::<i16>()];
                    out.try_reserve(frame.len())
                        .map_err(|_allocation_error| Error::OutputFull)?;
                    out.extend_from_slice(frame);
                }
                code => return Err(Error::Status(code)),
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.system.is_null() {
            return;
        }
        // Teardown statuses are ignored: nothing can be done about them, and
        // `pico_terminate` releases whatever is left.
        if !self.handle.is_null() {
            // SAFETY: `handle` was created by `system` and is not used again.
            unsafe { ffi::pico_disposeEngine(self.system, &raw mut self.handle) };
        }
        // Releasing a voice definition that was never created only returns an
        // error status.
        // SAFETY: `system` is initialized and `VOICE` is NUL-terminated.
        unsafe { ffi::pico_releaseVoiceDefinition(self.system, VOICE.as_ptr().cast()) };
        for resource in self.resources.iter_mut().rev() {
            if !resource.is_null() {
                // SAFETY: `resource` was loaded into `system`, and no engine
                // uses it after `pico_disposeEngine`.
                unsafe { ffi::picotts_unload_resource(self.system, resource) };
            }
        }
        // SAFETY: `system` is initialized and has no engine left; `memory` is
        // freed only after this call, when the fields are dropped.
        unsafe { ffi::pico_terminate(&raw mut self.system) };
    }
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

/// Returns whether `resource` starts at a multiple of 4 bytes.
fn is_aligned(resource: &[u8]) -> bool {
    resource.as_ptr().addr().is_multiple_of(4)
}

/// Turns a PicoTTS status into a result.
fn check(status: ffi::Status) -> Result<(), Error> {
    if status == ffi::PICO_OK {
        Ok(())
    } else {
        Err(Error::Status(status))
    }
}
