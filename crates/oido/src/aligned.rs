//! Storage for model files that the parsers read in place.

/// A value stored at a 16-byte boundary.
///
/// The model parsers read `f32` tables straight from the file bytes, so the
/// bytes must be aligned. [`include_aligned_bytes!`](crate::include_aligned_bytes)
/// builds an aligned copy of a file at compile time.
///
/// # Examples
///
/// ```
/// let aligned = oido::Aligned([0u8; 4]);
/// assert_eq!(aligned.0.as_ptr().addr() % 16, 0);
/// ```
#[derive(Debug)]
#[repr(C, align(16))]
pub struct Aligned<B: ?Sized>(pub B);

/// Embeds a file in the program at a 16-byte boundary.
///
/// Expands to a `&'static Aligned<[u8]>`. The path is resolved like the path of
/// [`include_bytes!`].
#[macro_export]
macro_rules! include_aligned_bytes {
    ($path:expr $(,)?) => {{
        const ALIGNED: &$crate::Aligned<[u8]> = &$crate::Aligned(*::core::include_bytes!($path));
        ALIGNED
    }};
}

/// A zeroed buffer of `i8` that starts at a 16-byte boundary.
///
/// The vector loads of the ESP32-S3 read 16 bytes at a 16-byte boundary.
#[derive(Debug)]
pub(crate) struct AlignedBuffer {
    buffer: alloc::vec::Vec<i8>,
    start: usize,
    len: usize,
}

impl AlignedBuffer {
    /// Allocates `len` zeroed values.
    pub(crate) fn zeroed(len: usize) -> Result<Self, crate::TranscribeError> {
        let buffer: alloc::vec::Vec<i8> = crate::transcriber::zeroed(len + 15)?;
        // Offsets past 15 are impossible for bytes; the clamp keeps the slice
        // in bounds regardless, at the cost of the alignment.
        let start = buffer.as_ptr().align_offset(16).min(15);
        Ok(Self { buffer, start, len })
    }

    pub(crate) fn as_slice(&self) -> &[i8] {
        &self.buffer[self.start..][..self.len]
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [i8] {
        &mut self.buffer[self.start..][..self.len]
    }
}

impl core::ops::Deref for AlignedBuffer {
    type Target = [i8];

    fn deref(&self) -> &[i8] {
        self.as_slice()
    }
}

impl core::ops::DerefMut for AlignedBuffer {
    fn deref_mut(&mut self) -> &mut [i8] {
        self.as_mut_slice()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn should_allocate_a_buffer_at_a_16_byte_boundary() {
        for len in [1, 16, 1_000] {
            let mut buffer = super::AlignedBuffer::zeroed(len).unwrap();
            assert_eq!(buffer.as_slice().as_ptr().addr() % 16, 0);
            assert_eq!(buffer.as_mut_slice().len(), len);
            assert!(buffer.as_slice().iter().all(|&value| value == 0));
        }
    }

    #[test]
    fn should_embed_a_file_at_a_16_byte_boundary() {
        let embedded = crate::include_aligned_bytes!("aligned.rs");
        assert_eq!(embedded.0.as_ptr().addr() % 16, 0);
        assert_eq!(&embedded.0, include_bytes!("aligned.rs"));
    }
}
