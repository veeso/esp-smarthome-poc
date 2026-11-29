/*
 * Copyright (C) 2008-2009 SVOX AG, Baslerstr. 30, 8048 Zuerich, Switzerland
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 *
 * Modified for freestanding use: the string, formatting, memory, file, and
 * timer functions no longer call the C library, `picopal_atoi` wraps
 * out-of-range numbers instead of overflowing, and `picopal_quick_exp`
 * clears the low word of its result instead of leaving it uninitialized.
 */
/**
 * @file picopal.c
 *
 * pico platform abstraction layer
 *
 * Copyright (C) 2008-2009 SVOX AG, Baslerstr. 30, 8048 Zuerich, Switzerland
 * All rights reserved.
 *
 * History:
 * - 2009-04-20 -- initial version
 *
 */

#include <stdarg.h>

#include "picodefs.h"
#include "picopal.h"

#ifdef __cplusplus
extern "C" {
#endif
#if 0
}
#endif


picopal_int32 picopal_atoi(const picopal_char *s) {
    /* Unsigned, so that an out-of-range number wraps instead of overflowing. */
    picopal_uint32 value = 0;
    picopal_int8 negative = FALSE;

    while (*s == ' ' || (*s >= '\t' && *s <= '\r')) {
        s++;
    }
    if (*s == '-' || *s == '+') {
        negative = (*s == '-');
        s++;
    }
    while (*s >= '0' && *s <= '9') {
        value = value * 10 + (picopal_uint32)(*s - '0');
        s++;
    }
    return (picopal_int32)(negative ? 0U - value : value);
}

picopal_int32 picopal_strcmp(const picopal_char *a, const picopal_char *b) {
    while (*a != NULLC && *a == *b) {
        a++;
        b++;
    }
    return (picopal_int32)*a - (picopal_int32)*b;
}

picopal_int32 picopal_strncmp(const picopal_char *a, const picopal_char *b, picopal_objsize_t siz) {
    for (; siz > 0; siz--, a++, b++) {
        if (*a != *b || *a == NULLC) {
            return (picopal_int32)*a - (picopal_int32)*b;
        }
    }
    return 0;
}

picopal_objsize_t picopal_strlen(const picopal_char *s) {
    const picopal_char *end = s;

    while (*end != NULLC) {
        end++;
    }
    return (picopal_objsize_t)(end - s);
}

picopal_char *picopal_strchr(const picopal_char *s, picopal_char c) {
    for (;; s++) {
        if (*s == c) {
            return (picopal_char *)s;
        }
        if (*s == NULLC) {
            return NULL;
        }
    }
}

picopal_char *picopal_strstr(const picopal_char *s, const picopal_char *substr) {
    picopal_objsize_t len = picopal_strlen(substr);

    if (len == 0) {
        return (picopal_char *)s;
    }
    for (; *s != NULLC; s++) {
        if (picopal_strncmp(s, substr, len) == 0) {
            return (picopal_char *)s;
        }
    }
    return NULL;
}

picopal_char *picopal_strcpy(picopal_char *d, const picopal_char *s) {
    picopal_char *dst = d;

    while ((*(dst++) = *(s++)) != NULLC) {
    }
    return d;
}

picopal_char *picopal_strcat(picopal_char *dest, const picopal_char *src) {
    picopal_strcpy(dest + picopal_strlen(dest), src);
    return dest;
}


/* copy src into dst, but make sure that dst is not accessed beyond its size 'siz' and is allways NULLC-terminated.
 * 'siz' is the number of bytes of the destination, including one byte for NULLC!
 * returns the full length of the input string, not including termination NULLC (strlen(src)).
 * the copy is successfull without truncation if picopal_strlcpy(dst,src,siz) < siz */
picopal_objsize_t picopal_strlcpy(picopal_char *dst, const picopal_char *src, picopal_objsize_t siz)
{
        picopal_char *d = dst;
        const picopal_char *s = src;
        picopal_objsize_t n = siz;

        /* Copy as many bytes as will fit */
        if (n != 0) {
                while (--n != 0) {
                        if ((*(d++) = *(s++)) == NULLC) {
                                break;
                        }
                }
        }

        /* Not enough room in dst, add NULLC and traverse rest of src */
        if (n == 0) {
                if (siz != 0) {
                        *d = NULLC;                /* NULLC-terminate dst */
                }
                while (*(s++)) {}
                        ;
        }

        return(s - src - 1);        /* count does not include NULLC */
}


/* writes the decimal representation of 'value' and a NULLC into 'buf', which holds at least 12 bytes */
static void picopal_format_int(picopal_char *buf, int value)
{
    picopal_char digits[11];
    picopal_objsize_t count = 0;
    unsigned int magnitude = (value < 0) ? 0u - (unsigned int)value : (unsigned int)value;

    do {
        digits[count++] = (picopal_char)('0' + magnitude % 10u);
        magnitude /= 10u;
    } while (magnitude != 0u);

    if (value < 0) {
        *(buf++) = '-';
    }
    while (count > 0) {
        *(buf++) = digits[--count];
    }
    *buf = NULLC;
}


picopal_int16 picopal_sprintf(picopal_char * dst, const picopal_char *fmt, ...)
{
    picopal_objsize_t len;
    va_list args;

    va_start(args, fmt);
    len = picopal_vslprintf(dst, 256, fmt, args);
    va_end(args);
    if (len > 255) {
        len = 255;
    }
    dst[len] = NULLC;
    return (picopal_int16)len;
}


picopal_objsize_t picopal_vslprintf(picopal_char * dst, picopal_objsize_t siz, const picopal_char *fmt, va_list args) {
    picopal_char buf[21];
    picopal_char *d = dst;
    const picopal_char *f = fmt;
    picopal_char * b;
    picopal_objsize_t len, nnew, n = siz;
    picopal_int32 ival;
    picopal_char cval;
    picopal_objsize_t i = 0;

    if (!f) {
        f = (picopal_char *) "";
    }
    while (*f) {
        if (*f == '%') {
            switch (*(++f)) {
                case 'i':
                    f++;
                    ival = va_arg(args,int);
                    picopal_format_int(buf, ival);
                    b = buf;
                    break;
                case 'c':
                    f++;
                    cval = va_arg(args,int);
                    buf[0] = cval;
                    buf[1] = NULLC;
                    b = buf;
                    break;
                case 's':
                    f++;
                    b = (picopal_char *) va_arg(args, char*);
                    break;
                default:
                    if (n > 0) {
                        (*d++) = '%';
                        n--;
                    }
                    i++;
                    b = NULL;
                    break;
            }
            if (b) {
                len = picopal_strlcpy(d,b,n); /* n1 is the actual length of sval */
                i += len;
                nnew = (n > len) ? n-len : 0; /* nnew is the new value of n */
                d += (n - nnew);
                n = nnew;
            }
        } else {
            if (n) {
                (*d++) = (*f);
                n--;
            }
            i++;
            f++;
        }
    }

    return i;
}

picopal_objsize_t picopal_slprintf(picopal_char * dst, picopal_objsize_t siz, const picopal_char *fmt, /*args*/ ...) {
    picopal_objsize_t i;
    va_list args;

    va_start(args, fmt);
    i = picopal_vslprintf(dst, siz, fmt, args);
    va_end(args);
    return i;

}


/* copies 'length' bytes from 'src' to 'dest'. (regions may be overlapping) no error checks! */
void * picopal_mem_copy(const void * src, void * dst, picopal_objsize_t length)
{
    return __builtin_memmove(dst, src, (size_t) length);
}

/* sets 'length' bytes starting at dest[0] to 'byte_val' */
void * picopal_mem_set(void * dest, picopal_uint8 byte_val, picopal_objsize_t length)
{
    return __builtin_memset(dest, (int) byte_val, (size_t) length);
}

/* *************************************************/
/* fixed-point math                                */
/* *************************************************/

/* *************************************************/
/* transcendent math                                */
/* *************************************************/


picopal_double picopal_cos(const picopal_double cos_arg)
{
    return (picopal_double) cos((double)cos_arg);
}
picopal_double picopal_sin(const picopal_double sin_arg)
{
    return (picopal_double) sin((double) sin_arg);
}
picopal_double picopal_fabs(const picopal_double fabs_arg)
{
    return (picopal_double) fabs((double) fabs_arg);
}


/* *************************************************/
/* file access                                     */
/* *************************************************/
#define PICOPAL_EOL '\n'

picopal_char picopal_eol(void)
{
    return PICOPAL_EOL;
}

/* Resources are loaded from memory, so there is no file system: every file
   function fails. */
picopal_File picopal_fopen (picopal_char filename[], picopal_access_mode mode)
{
    (void) filename;
    (void) mode;
    return (picopal_File) NULL;
}


picopal_File picopal_get_fnil (void)
{
    return (picopal_File) NULL;
}


picopal_int8 picopal_is_fnil (picopal_File f)
{
    return (NULL == f);
}

pico_status_t picopal_fflush (picopal_File f)
{
    (void) f;
    return PICO_ERR_OTHER;
}


pico_status_t picopal_fclose (picopal_File f)
{
    (void) f;
    return PICO_ERR_OTHER;
}



picopal_uint32 picopal_flength (picopal_File stream)
{
    (void) stream;
    return 0;
}

picopal_uint8 picopal_feof (picopal_File stream)
{
    (void) stream;
    return 1;
}

pico_status_t picopal_fseek (picopal_File f, picopal_uint32 offset, picopal_int8 seekmode)
{
    (void) f;
    (void) offset;
    (void) seekmode;
    return PICO_ERR_OTHER;
}

pico_status_t picopal_fget_char (picopal_File f, picopal_char * ch)
{
    (void) f;
    *ch = NULLC;
    return PICO_ERR_OTHER;
}

picopal_objsize_t picopal_fread_bytes (picopal_File f, void * ptr, picopal_objsize_t objsize, picopal_uint32 nobj)
{
    (void) f;
    (void) ptr;
    (void) objsize;
    (void) nobj;
    return 0;
}

picopal_objsize_t picopal_fwrite_bytes (picopal_File f, void * ptr, picopal_objsize_t objsize, picopal_uint32 nobj)
{
    (void) f;
    (void) ptr;
    (void) objsize;
    (void) nobj;
    return 0;
}

pico_status_t picopal_fput_char (picopal_File f, picopal_char ch)
{
    (void) f;
    (void) ch;
    return PICO_ERR_OTHER;
}

pico_status_t picopal_remove (picopal_char filename[])
{
    (void) filename;
    return PICO_ERR_OTHER;
}

pico_status_t picopal_rename (picopal_char oldname[], picopal_char newname[])
{
    (void) oldname;
    (void) newname;
    return PICO_ERR_OTHER;
}

/* *************************************************/
/* functions for debugging/testing purposes only   */
/* *************************************************/

void *picopal_mpr_alloc(picopal_objsize_t size)
{
    (void) size;
    return NULL;
}

void picopal_mpr_free(void **p)
{
    *p = NULL;
}

pico_status_t picopal_mpr_protect(void *addr, picopal_objsize_t len, picopal_int16 prot)
{
    (void) addr;
    (void) len;
    (void) prot;
    return PICO_ERR_OTHER;
}
/*
 *  Reference:
 * A Fast, Compact Approximation of the Exponential Function by Nicol N. Schraudolph in Neural Computation, 11,853-862 (1999)
 * See also: http://www-h.eng.cam.ac.uk/help/tpl/programs/Matlab/mex.html
 *
 */
picopal_double picopal_quick_exp(const picopal_double y) {
    union {
        picopal_double d;
          struct {
            #if PICO_ENDIANNESS == ENDIANNESS_LITTLE /* little endian */
              picopal_int32 j,i;
            #else
              picopal_int32 i,j;
            #endif
          } n;

    } _eco;
    _eco.n.i = (picopal_int32)(1512775.3951951856938297995605697f * y) + 1072632447;
    _eco.n.j = 0;
    return _eco.d;
}


/* *************************************************/
/* timer                                           */
/* *************************************************/

void picopal_get_timer(picopal_uint32 * sec, picopal_uint32 * usec)
{
    *sec = 0;
    *usec = 0;
}

#ifdef __cplusplus
}
#endif

/* End picopal.c */
