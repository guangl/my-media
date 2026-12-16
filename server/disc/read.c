// Unprivileged worker for native, seekable optical reads. Libraries resolve
// local credentials themselves. Never accept key material over the wire.
#include <dvdread/dvd_reader.h>
#include <inttypes.h>
#include <libbluray/bluray.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

FILE *reply;
int menu(const char *path, int dvd);
static unsigned char buffer[192 * 2048];

static int read_range(BLURAY *bd, dvd_file_t *dvd, uint64_t pos,
                      uint64_t left) {
  if (bd) {
    uint64_t size = bd_get_title_size(bd);
    if (pos >= size || left > size - pos)
      return 0;
    int64_t real = pos < sizeof(buffer) ? 0 : bd_seek(bd, pos);
    if (real < 0 || (uint64_t)real > pos)
      return 0;
    // Blu-ray seeks can land on the preceding access point.
    while ((uint64_t)real < pos) {
      uint64_t gap = pos - real;
      int n = bd_read(bd, buffer, gap > sizeof(buffer) ? sizeof(buffer) : gap);
      if (n <= 0)
        return 0;
      real += n;
    }
  }
  while (left) {
    size_t skip = dvd ? pos % 2048 : 0;
    size_t take = left > sizeof(buffer) - skip ? sizeof(buffer) - skip : left;
    if (dvd) {
      if (pos / 2048 > INT32_MAX)
        return 0;
      size_t count = (take + skip + 2047) / 2048;
      if (DVDReadBlocks(dvd, pos / 2048, count, buffer) != (ssize_t)count)
        return 0;
      // A missing CSS provider may return still-scrambled sectors.
      for (size_t i = 0; i < count; i++) {
        const uint8_t *p = buffer + i * 2048;
        if (!memcmp(p, "\0\0\1\xba", 4) && !memcmp(p + 14, "\0\0\1", 3) &&
            (p[17] == 0xbd || (p[17] >= 0xc0 && p[17] <= 0xef)) &&
            (p[20] & 0x30))
          return 0;
      }
    } else {
      int n = bd_read(bd, buffer, take);
      if (n <= 0)
        return 0;
      take = n;
    }
    if (fwrite(buffer + skip, 1, take, reply) != take)
      return 0;
    pos += take;
    left -= take;
  }
  return 1;
}

int main(int argc, char **argv) {
  reply = fdopen(dup(STDOUT_FILENO), "wb");
  if (!reply || dup2(STDERR_FILENO, STDOUT_FILENO) < 0)
    return 2;
  if (argc < 4)
    return 2;
  int dvd = strcmp(argv[2], "dvd") == 0;
  if (!dvd && strcmp(argv[2], "bd"))
    return 2;
  alarm(90);
  if (!strcmp(argv[1], "menu"))
    return menu(argv[3], dvd);
  if (argc != 6 || strcmp(argv[1], "read"))
    return 2;
  unsigned title = strtoul(argv[4], NULL, 10),
           angle = strtoul(argv[5], NULL, 10);
  BLURAY *bd = NULL;
  dvd_reader_t *reader = NULL;
  dvd_file_t *vob = NULL;
  if (dvd) {
    if (title < 1 || title > 99 || !(reader = DVDOpen(argv[3])))
      return 3;
    vob = DVDOpenFile(reader, title, DVD_READ_TITLE_VOBS);
    if (!vob)
      return 3;
  } else {
    bd = bd_open(argv[3], NULL);
    if (!bd)
      return 3;
    const BLURAY_DISC_INFO *info = bd_get_disc_info(bd);
    if (!info || (info->aacs_detected && !info->aacs_handled) ||
        (info->bdplus_detected && !info->bdplus_handled))
      return 4;
    if (!bd_get_titles(bd, TITLES_ALL, 0) || !bd_select_playlist(bd, title) ||
        (angle > 1 && !bd_select_angle(bd, angle - 1)))
      return 3;
  }
  uint64_t offset, length;
  while (scanf("%" SCNu64 " %" SCNu64, &offset, &length) == 2) {
    alarm(0);
    if (!read_range(bd, vob, offset, length))
      return 5;
    alarm(90);
  }
  if (bd)
    bd_close(bd);
  if (vob)
    DVDCloseFile(vob);
  if (reader)
    DVDClose(reader);
  return fflush(reply) != 0;
}
