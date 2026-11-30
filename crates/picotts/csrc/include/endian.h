/*
 * Byte order definitions for `picopltf.h`.
 *
 * `picopltf.h` includes `<endian.h>` and picks big-endian when
 * `__BYTE_ORDER == __BIG_ENDIAN`, which also holds when neither macro is
 * defined. macOS and the default newlib of the Xtensa toolchain have no
 * `<endian.h>`, and the Xtensa `<machine/endian.h>`, which its picolibc
 * `<endian.h>` includes, defines only `_BYTE_ORDER` and `BYTE_ORDER`, so
 * PicoTTS would treat the ESP32-S3 as big-endian. This header comes first in
 * the include path, so it deliberately shadows the C library's `<endian.h>`
 * on Linux as well. The build script only compiles PicoTTS for
 * little-endian targets.
 */
#ifndef PICOTTS_ENDIAN_H
#define PICOTTS_ENDIAN_H

#define __LITTLE_ENDIAN 1234
#define __BIG_ENDIAN 4321
#define __BYTE_ORDER __LITTLE_ENDIAN

#endif /* PICOTTS_ENDIAN_H */
