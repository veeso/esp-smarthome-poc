/* Copyright (C) 2024 DiUS Computing Pty Ltd.
 * Licensed under the Apache 2.0 license.
 *
 * @author J Mattsson <jmattsson@dius.com.au>
 *
 * Modified from esp-picotts `esp_picorsrc.c`: the loader takes the size of
 * the resource, checks the bounds of its outer header and data area, rejects
 * an empty or misaligned data area, reads unsigned bytes, and never treats
 * the borrowed resource memory as allocated.
 */
#include <stdint.h>

#include "picoapi.h"
#include "picoapid.h"
#include "picorsrc.h"

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wimplicit-fallthrough"
#pragma GCC diagnostic ignored "-Wunused-but-set-variable"
#pragma GCC diagnostic ignored "-Wunused-function"
// We need access to the internal definitions in order to implement an
// alternative resource loader, hence this unorthodox include
#include "picorsrc.c"

#pragma GCC diagnostic pop

pico_status_t picotts_load_resource(pico_System sys, const uint8_t *raw, uint32_t size, pico_Resource *out);
pico_status_t picotts_unload_resource(pico_System sys, pico_Resource *resource);

enum {
  SVOXHDR_OFFS = 0, // first 13 bytes = " (C) SVOX AG " downshifted by 0x20
  HEADER_LEN_OFFS = 13, // header length read as le u16 after that
  DATA_OFFS = HEADER_LEN_OFFS + 2,
  DATA_LEN_SIZE = 4, // data length read as le u32 after the header
};


static uint16_t picotts_load_u16(const uint8_t *raw, uint32_t offs)
{
  uint16_t a = raw[offs];
  uint16_t b = raw[offs+1];
  return (uint16_t)(b << 8 | a);
}

static uint32_t picotts_load_u32(const uint8_t *raw, uint32_t offs)
{
  uint32_t a = raw[offs];
  uint32_t b = raw[offs+1];
  uint32_t c = raw[offs+2];
  uint32_t d = raw[offs+3];
  return d << 24 | c << 16 | b << 8 | a;
}


static pico_status_t picotts_verify_svox_header(const uint8_t *raw)
{
  const char marker[] = " (C) SVOX AG ";
  for (unsigned i = 0; i < sizeof(marker) -1; ++i)
  {
    if (raw[i] != (uint8_t)(marker[i] - 0x20))
      return PICO_EXC_FILE_CORRUPT;
  }
  return PICO_OK;
}


pico_status_t picotts_load_resource(pico_System sys, const uint8_t *raw, uint32_t size, pico_Resource *out)
{
  picorsrc_Resource *resource = (picorsrc_Resource *)out;
  picorsrc_ResourceManager this = sys->rm;

  if (((uintptr_t)raw % 4) != 0)
    return PICO_ERR_OTHER;
  if (size < DATA_OFFS)
    return PICO_EXC_FILE_CORRUPT;
  if (picotts_verify_svox_header(raw + SVOXHDR_OFFS) != PICO_OK)
    return PICO_EXC_FILE_CORRUPT;

  uint32_t hdrlen1 = picotts_load_u16(raw, HEADER_LEN_OFFS);
  if ((uint32_t)DATA_OFFS + hdrlen1 > size)
    return PICO_EXC_FILE_CORRUPT;
  // The header is copied so that the parser finds a terminator inside it.
  if (hdrlen1 > PICOOS_MAX_HEADER_STRING_LEN - 1)
    return PICO_EXC_FILE_CORRUPT;

  const uint8_t *data = raw + DATA_OFFS + hdrlen1;
  if ((uint64_t)DATA_OFFS + hdrlen1 + DATA_LEN_SIZE > size)
    return PICO_EXC_FILE_CORRUPT;
  uint32_t len = picotts_load_u32(data, 0);
  if ((uint64_t)DATA_OFFS + hdrlen1 + DATA_LEN_SIZE + len > size)
    return PICO_EXC_FILE_CORRUPT;
  data += DATA_LEN_SIZE;
  // The knowledge base list reads the first data byte unconditionally, so an
  // empty data area would be read past its end. Genuine lingware starts its
  // data area at a multiple of 4 bytes, so a resource that does not is not
  // PicoTTS lingware.
  if (len == 0)
    return PICO_EXC_FILE_CORRUPT;
  if (((uintptr_t)data % 4) != 0)
    return PICO_EXC_FILE_CORRUPT;

  picorsrc_Resource res = picorsrc_newResource(this->common->mm);
  if (res == NULL)
    return picoos_emRaiseException(this->common->em, PICO_EXC_OUT_OF_MEM, NULL, NULL);

  if (this->numResources >= PICO_MAX_NUM_RESOURCES)
  {
    picoos_deallocate(this->common->mm, (void *)&res);
    return picoos_emRaiseException(this->common->em, PICO_EXC_MAX_NUM_EXCEED,
      NULL, (picoos_char *)"no more than %i resources", PICO_MAX_NUM_RESOURCES);
  }

  // This effectively covers the readHeader() step in picorsrc_loadResource()
  picoos_file_header_t header;
  picoos_mem_set(&header, 0, sizeof(header));
  picoos_mem_copy(raw + DATA_OFFS, this->tmpHeader, hdrlen1);
  this->tmpHeader[hdrlen1] = NULLC;
  pico_status_t status = picoos_hdrParseHeader(&header, this->tmpHeader);

  if (status == PICO_OK &&
      isResourceLoaded(this, header.field[PICOOS_HEADER_NAME].value))
    status = PICO_WARN_RESOURCE_DOUBLE_LOAD;

  if (status == PICO_OK)
  {
    // The resource borrows the caller's memory, which must stay valid until
    // it is unloaded. `raw_mem` stays NULL because nothing was allocated, so
    // neither disposal nor unloading frees it.
    // PicoTTS never writes to a knowledge base, so dropping const is sound.
    res->start = (picoos_uint8 *)(uintptr_t)data;

    // Note resource unique name
    picoos_objsize_t n = picoos_strlcpy(
      res->name, header.field[PICOOS_HEADER_NAME].value,
      PICORSRC_MAX_RSRC_NAME_SIZ);
    if (n >= PICORSRC_MAX_RSRC_NAME_SIZ)
    {
      status = PICO_ERR_INDEX_OUT_OF_RANGE;
      picoos_emRaiseException(
          this->common->em, PICO_ERR_INDEX_OUT_OF_RANGE, NULL,
          (picoos_char *)"resource %s", res->name);
    }
  }

  if (status == PICO_OK)
  {
    const picoos_uint8 *ctype = header.field[PICOOS_HEADER_CONTENT_TYPE].value;
    if (picoos_strcmp(ctype, PICORSRC_FIELD_VALUE_TEXTANA) == 0)
      res->type = PICORSRC_TYPE_TEXTANA;
    else if (picoos_strcmp(ctype, PICORSRC_FIELD_VALUE_SIGGEN) == 0)
      res->type = PICORSRC_TYPE_SIGGEN;
    else
      res->type = PICORSRC_TYPE_OTHER;

    // Create kb list from resource
    status = picorsrc_getKbList(this, res->start, len, &res->kbList);
  }

  if (status == PICO_OK)
  {
    res->next = this->resources;
    this->resources = res;
    this->numResources++;
    *resource = res;
  }
  else {
    picorsrc_disposeResource(this->common->mm, &res);
  }
  return status;
}


pico_status_t picotts_unload_resource(pico_System sys, pico_Resource *resource)
{
  picorsrc_Resource *inResource = (picorsrc_Resource *)resource;
  picorsrc_ResourceManager this = sys->rm;

  picorsrc_Resource r1, r2, rsrc;

  if (inResource == NULL || *inResource == NULL)
    return PICO_ERR_NULLPTR_ACCESS;
  else
    rsrc = *inResource;

  if (rsrc->lockCount > 0)
    return PICO_EXC_RESOURCE_BUSY;

  r1 = NULL;
  r2 = this->resources;
  while (r2 != NULL && r2 != rsrc) {
    r1 = r2;
    r2 = r2->next;
  }
  if (NULL == r2)
    return PICO_ERR_OTHER;    /* didn't find resource in rm! */
  else if (NULL == r1)
    this->resources = rsrc->next;
  else
    r1->next = rsrc->next;

  if (NULL != rsrc->kbList)
    picorsrc_releaseKbList(this, &rsrc->kbList);

  picoos_deallocate(this->common->mm, (void **)inResource);
  this->numResources--;

  return PICO_OK;
}
