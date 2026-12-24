// Exercise the private libbluray callbacks without requiring a JVM or a disc.
#include <assert.h>
#include "../../server/disc/menu.c"

FILE *reply;

static void java_plane(void) {
  argb(NULL, &(BD_ARGB_OVERLAY){.cmd = BD_ARGB_OVERLAY_INIT, .w = 4, .h = 2});
  assert(pixels && !changed);
  const uint32_t frame[] = {0xffff0000, 0xff00ff00, 99, 0xff0000ff, 0, 99};
  BD_ARGB_OVERLAY draw = {.cmd = BD_ARGB_OVERLAY_DRAW, .x = 1, .w = 2,
                          .h = 2, .stride = 3, .argb = frame};
  argb(NULL, &draw);
  assert(!changed && pixels[1] == frame[0] && pixels[2] == frame[1]);
  assert(!pixels[3] && pixels[5] == frame[3] && !pixels[6]);
  draw.x = 3;
  argb(NULL, &draw);
  draw.x = 0;
  draw.stride = 1;
  argb(NULL, &draw);
  assert(!pixels[0] && !pixels[3]);
  argb(NULL, &(BD_ARGB_OVERLAY){.cmd = BD_ARGB_OVERLAY_FLUSH});
  assert(changed);
  reply = tmpfile();
  assert(reply && respond("-", 900, 0) && !changed);
  rewind(reply);
  size_t size;
  char header[80];
  assert(fgets(header, sizeof(header), reply));
  assert(sscanf(header, "- 900 0 0 %zu", &size) == 1 && size > 0);
  png_image image = {.version = PNG_IMAGE_VERSION};
  assert(png_image_begin_read_from_stdio(&image, reply));
  assert(image.width == 4 && image.height == 2);
  image.format = PNG_FORMAT_RGBA;
  uint8_t data[32];
  assert(png_image_finish_read(&image, NULL, data, 0, NULL));
  assert(!memcmp(data + 4, "\xff\0\0\xff\0\xff\0\xff", 8));
  assert(!memcmp(data + 20, "\0\0\xff\xff", 4));
  png_image_free(&image);
  fclose(reply);
  argb(NULL, &(BD_ARGB_OVERLAY){.cmd = BD_ARGB_OVERLAY_CLOSE});
  assert(!pixels && !width && !height);
}

static void interactive_plane(void) {
  BD_OVERLAY event = {.plane = BD_OVERLAY_IG, .cmd = BD_OVERLAY_INIT, .w = 3, .h = 2};
  graphics(NULL, &event);
  assert(pixels);
  BD_PG_PALETTE_ENTRY palette[256] = {0};
  palette[1] = (BD_PG_PALETTE_ENTRY){.Y = 16, .Cb = 128, .Cr = 128, .T = 255};
  palette[2] = (BD_PG_PALETTE_ENTRY){.Y = 255, .Cb = 128, .Cr = 128, .T = 255};
  BD_PG_RLE_ELEM runs[] = {{.len = 4, .color = 1}, {.len = 2, .color = 2}};
  event.palette = palette;
  event.img = runs;
  event.cmd = BD_OVERLAY_DRAW;
  graphics(NULL, &event);
  assert(pixels[0] == 0xff000000 && pixels[3] == pixels[0]);
  assert(pixels[4] == 0xffffffff && pixels[5] == pixels[4]);
  event.palette = NULL;
  event.cmd = BD_OVERLAY_WIPE;
  event.x = event.y = event.w = event.h = 1;
  graphics(NULL, &event);
  assert(!pixels[4] && pixels[5] == 0xffffffff);
  event.cmd = BD_OVERLAY_DRAW;
  runs[0].len = 0;
  graphics(NULL, &event);
  assert(!pixels[4]);
  event.cmd = BD_OVERLAY_HIDE;
  event.plane = BD_OVERLAY_PG;
  graphics(NULL, &event);
  assert(pixels[0]);
  event.plane = BD_OVERLAY_IG;
  graphics(NULL, &event);
  assert(!pixels[0] && !pixels[5]);
  event.cmd = BD_OVERLAY_CLOSE;
  graphics(NULL, &event);
  assert(!pixels && !width && !height);
}

int main(void) {
  java_plane();
  interactive_plane();
  return 0;
}
