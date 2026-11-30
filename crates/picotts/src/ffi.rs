//! Raw bindings to the PicoTTS C API in `pico/lib/picoapi.h` and to the
//! in-memory resource loader in `csrc/picorsrc_mem.c`.

use core::ffi::{c_char, c_int, c_void};

/// Opaque PicoTTS system, the owner of the memory and the resources.
#[repr(C)]
pub(crate) struct pico_system {
    _private: [u8; 0],
}

/// Opaque loaded lingware resource.
#[repr(C)]
pub(crate) struct pico_resource {
    _private: [u8; 0],
}

/// Opaque synthesis engine.
#[repr(C)]
pub(crate) struct pico_engine {
    _private: [u8; 0],
}

/// Handle of a [`pico_system`], `pico_System` in C.
pub(crate) type System = *mut pico_system;
/// Handle of a [`pico_resource`], `pico_Resource` in C.
pub(crate) type Resource = *mut pico_resource;
/// Handle of a [`pico_engine`], `pico_Engine` in C.
pub(crate) type Engine = *mut pico_engine;
/// Return code of every PicoTTS function, `pico_Status` in C.
pub(crate) type Status = c_int;

/// The call succeeded.
pub(crate) const PICO_OK: Status = 0;
/// `pico_getData` has no more input to synthesize.
pub(crate) const PICO_STEP_IDLE: Status = 200;
/// `pico_getData` is still synthesizing.
pub(crate) const PICO_STEP_BUSY: Status = 201;
/// `pico_resetEngine` mode that restores the state of a new engine, also after
/// an error.
pub(crate) const PICO_RESET_FULL: i32 = 0;
/// Size in bytes of a `pico_Retstring`, including the terminating NUL.
pub(crate) const RETSTRING_SIZE: usize = 200;

unsafe extern "C" {
    /// Initializes a system that uses `size` bytes at `memory`.
    pub(crate) fn pico_initialize(
        memory: *mut c_void,
        size: u32,
        out_system: *mut System,
    ) -> Status;

    /// Terminates a system that has no engine left.
    pub(crate) fn pico_terminate(system: *mut System) -> Status;

    /// Writes the unique name of a resource into a `pico_Retstring`.
    pub(crate) fn pico_getResourceName(
        system: System,
        resource: Resource,
        out_name: *mut c_char,
    ) -> Status;

    /// Creates an empty voice definition named `voice_name`.
    pub(crate) fn pico_createVoiceDefinition(system: System, voice_name: *const u8) -> Status;

    /// Adds the resource named `resource_name` to a voice definition.
    pub(crate) fn pico_addResourceToVoiceDefinition(
        system: System,
        voice_name: *const u8,
        resource_name: *const u8,
    ) -> Status;

    /// Releases the voice definition named `voice_name`.
    pub(crate) fn pico_releaseVoiceDefinition(system: System, voice_name: *const u8) -> Status;

    /// Creates the engine of a system for a defined voice.
    pub(crate) fn pico_newEngine(
        system: System,
        voice_name: *const u8,
        out_engine: *mut Engine,
    ) -> Status;

    /// Disposes an engine and clears its handle.
    pub(crate) fn pico_disposeEngine(system: System, engine: *mut Engine) -> Status;

    /// Copies up to `text_size` bytes of UTF-8 text into the engine input.
    pub(crate) fn pico_putTextUtf8(
        engine: Engine,
        text: *const u8,
        text_size: i16,
        out_bytes_put: *mut i16,
    ) -> Status;

    /// Runs one synthesis step and writes up to `buffer_size` bytes of samples.
    pub(crate) fn pico_getData(
        engine: Engine,
        out_buffer: *mut c_void,
        buffer_size: i16,
        out_bytes_received: *mut i16,
        out_data_type: *mut i16,
    ) -> Status;

    /// Clears the input and output buffers of an engine.
    pub(crate) fn pico_resetEngine(engine: Engine, reset_mode: i32) -> Status;

    /// Loads a resource that borrows `size` bytes at `raw`, which must be
    /// 4-byte aligned and outlive the resource.
    pub(crate) fn picotts_load_resource(
        system: System,
        raw: *const u8,
        size: u32,
        out_resource: *mut Resource,
    ) -> Status;

    /// Unloads a resource that no engine uses and clears its handle.
    pub(crate) fn picotts_unload_resource(system: System, resource: *mut Resource) -> Status;
}
