// A private navigation VM per open menu. The parent sends one key per line.
// Each reply contains a title transition or a video sample plus a PNG plane.
#include <dvdnav/dvdnav.h>
#include <libbluray/bluray.h>
#include <libbluray/keys.h>
#include <libbluray/overlay.h>
#include <png.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern FILE *reply;
static uint8_t sample[4 * 1024 * 1024];
static size_t used;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static uint32_t *pixels;
static unsigned width, height;
static int changed;

static void init(unsigned w, unsigned h) {
  free(pixels);
  pixels = NULL;
  if (w && h && w <= 4096 && h <= 2160)
    pixels = calloc(w * h, 4);
  width = pixels ? w : 0;
  height = pixels ? h : 0;
  changed = 1;
}

static int respond(const char *title, uint64_t ms, int button) {
  pthread_mutex_lock(&lock);
  void *data = NULL;
  png_alloc_size_t n = 0;
  if (pixels) {
    png_image png = {.version = PNG_IMAGE_VERSION,
                     .width = width,
                     .height = height,
                     .format = PNG_FORMAT_BGRA};
    if (png_image_write_to_memory(&png, NULL, &n, 0, pixels, 0, NULL) &&
        n <= 36 * 1024 * 1024) {
      data = malloc(n);
      if (!data ||
          !png_image_write_to_memory(&png, data, &n, 0, pixels, 0, NULL))
        n = 0;
    } else
      n = 0;
    png_image_free(&png);
  }
  changed = 0;
  pthread_mutex_unlock(&lock);
  fprintf(reply, "%s %llu %d %zu %zu\n", title, (unsigned long long)ms, button,
          used, (size_t)n);
  if (used)
    fwrite(sample, 1, used, reply);
  if (n)
    fwrite(data, 1, n, reply);
  free(data);
  used = 0;
  alarm(90);
  return fflush(reply) == 0;
}

static int dvd_menu(const char *path) {
  dvdnav_t *d = NULL;
  if (dvdnav_open(&d, path) != DVDNAV_STATUS_OK)
    return 3;
  dvdnav_set_PGC_positioning_flag(d, 1);
  int key, vts = 0, still = 0;
  while (scanf("%d", &key) == 1) {
    pci_t *pci = dvdnav_get_current_nav_pci(d);
    if (key == 10 || key == 11) {
      dvdnav_menu_call(d, key == 10 ? DVD_MENU_Title : DVD_MENU_Root);
      still = 0;
    } else if (pci) {
      if (key == 12)
        dvdnav_upper_button_select(d, pci);
      if (key == 13)
        dvdnav_lower_button_select(d, pci);
      if (key == 14)
        dvdnav_left_button_select(d, pci);
      if (key == 15)
        dvdnav_right_button_select(d, pci);
      if (key == 16 && dvdnav_button_activate(d, pci) == DVDNAV_STATUS_OK)
        still = 0;
    }
    int32_t title = 0, chapter = 0, button = 0;
    char target[32] = "-";
    uint64_t ms = 0;
    for (int i = 0; !still && i < 4096 && used + 2048 <= sizeof(sample); i++) {
      uint8_t block[2048];
      int32_t ev = 0, len = 0;
      if (dvdnav_get_next_block(d, block, &ev, &len) != DVDNAV_STATUS_OK)
        return 5;
      if (ev == DVDNAV_STOP)
        return 5;
      if (ev == DVDNAV_WAIT)
        dvdnav_wait_skip(d);
      if (ev == DVDNAV_VTS_CHANGE) {
        dvdnav_vts_change_event_t change;
        memcpy(&change, block, sizeof(change));
        vts = change.new_vtsN;
        used = 0;
      }
      if (ev == DVDNAV_STILL_FRAME) {
        still = 1;
        break;
      }
      if (ev == DVDNAV_NAV_PACKET && dvdnav_is_domain_vts(d) && vts > 0 &&
          dvdnav_current_title_info(d, &title, &chapter) == DVDNAV_STATUS_OK &&
          title > 0) {
        if (key == 0 &&
            dvdnav_menu_call(d, DVD_MENU_Root) == DVDNAV_STATUS_OK) {
          key = 10;
          continue;
        }
        snprintf(target, sizeof(target), "VTS_%02d", vts);
        int64_t clock = dvdnav_get_current_time(d);
        if (clock > 0)
          ms = clock / 90;
        used = 0;
        break;
      }
      if (ev == DVDNAV_BLOCK_OK && len == 2048) {
        memcpy(sample + used, block, 2048);
        used += 2048;
      }
    }
    pci = dvdnav_get_current_nav_pci(d);
    dvdnav_get_current_highlight(d, &button);
    uint32_t w = 0, h = 0;
    init(720,
         dvdnav_get_video_resolution(d, &w, &h) == DVDNAV_STATUS_OK && h > 0
             ? h
             : 576);
    dvdnav_highlight_area_t a;
    if (pixels && pci && button > 0 &&
        dvdnav_get_highlight_area(pci, button, 0, &a) == DVDNAV_STATUS_OK) {
      for (unsigned y = a.sy; y <= a.ey && y < height; y++)
        for (unsigned x = a.sx; x <= a.ex && x < width; x++)
          pixels[y * width + x] =
              (x < a.sx + 4u || x + 4 > a.ex || y < a.sy + 4u || y + 4 > a.ey)
                  ? 0xffffc040
                  : 0x48ffcc00;
    }
    if (!respond(target, ms, button))
      break;
  }
  dvdnav_close(d);
  return 0;
}

static void argb(void *ctx, const BD_ARGB_OVERLAY *o) {
  (void)ctx;
  pthread_mutex_lock(&lock);
  if (!o || o->cmd == BD_ARGB_OVERLAY_CLOSE)
    init(0, 0);
  else if (o->cmd == BD_ARGB_OVERLAY_INIT) {
    init(o->w, o->h);
    // The Java scene is painted asynchronously after allocating the plane.
    changed = 0;
  } else if (o->cmd == BD_ARGB_OVERLAY_DRAW && pixels && o->argb &&
           o->stride >= o->w && o->x + o->w <= width && o->y + o->h <= height) {
    for (unsigned i = 0; i < o->h; i++)
      memcpy(&pixels[(i + o->y) * width + o->x],
             o->argb + (size_t)i * o->stride, 4 * o->w);
  } else if (o->cmd == BD_ARGB_OVERLAY_FLUSH) {
    changed = 1;
  }
  pthread_mutex_unlock(&lock);
}
static unsigned clamp(int v) { return v < 0 ? 0 : v > 255 ? 255 : (unsigned)v; }
static void graphics(void *ctx, const BD_OVERLAY *o) {
  (void)ctx;
  if (!o || o->plane != BD_OVERLAY_IG)
    return;
  pthread_mutex_lock(&lock);
  static uint32_t palette[256];
  if (o->cmd == BD_OVERLAY_INIT)
    init(o->w, o->h);
  if (o->cmd == BD_OVERLAY_CLOSE)
    init(0, 0);
  if (o->cmd == BD_OVERLAY_FLUSH)
    changed = 1;
  if (pixels && (o->cmd == BD_OVERLAY_CLEAR || o->cmd == BD_OVERLAY_HIDE))
    memset(pixels, 0, width * height * 4);
  if (o->palette)
    for (int i = 0; i < 256; i++) {
      BD_PG_PALETTE_ENTRY c = o->palette[i];
      int y = 298 * (c.Y - 16), u = c.Cb - 128, v = c.Cr - 128;
      palette[i] = ((uint32_t)c.T << 24) | (clamp((y + 459 * v) / 256) << 16) |
                   (clamp((y - 55 * u - 136 * v) / 256) << 8) |
                   clamp((y + 541 * u) / 256);
    }
  if (pixels && o->x + o->w <= width && o->y + o->h <= height) {
    if (o->cmd == BD_OVERLAY_WIPE)
      for (unsigned i = 0; i < o->h; i++)
        memset(pixels + (i + o->y) * width + o->x, 0, 4 * o->w);
    if (o->cmd == BD_OVERLAY_DRAW && o->img) {
      const BD_PG_RLE_ELEM *run = o->img;
      unsigned left = 0, color = 0;
      for (unsigned y = 0; y < o->h; y++)
        for (unsigned x = 0; x < o->w; x++) {
          if (!left) {
            left = run->len;
            color = run->color;
            run++;
            if (!left || color > 255)
              goto out;
          }
          pixels[(y + o->y) * width + o->x + x] = palette[color];
          left--;
        }
    }
  }
out:
  pthread_mutex_unlock(&lock);
}

static int bluray_menu(const char *path) {
  BLURAY *bd = bd_open(path, NULL);
  if (!bd)
    return 3;
  const BLURAY_DISC_INFO *info = bd_get_disc_info(bd);
  if (!info)
    return 3;
  if (info->bdj_detected) {
    if (!getenv("MYMEDIA_ALLOW_BDJ") || !info->bdj_handled)
      return 6;
  }
  bd_register_overlay_proc(bd, NULL, graphics);
  bd_register_argb_overlay_proc(bd, NULL, argb, NULL);
  if (!bd_play(bd))
    return 5;
  int key, menu = 0, playlist = -1;
  int awaiting_scene = info->bdj_detected;
  while (scanf("%d", &key) == 1) {
    if (key == 10)
      bd_menu_call(bd, -1);
    else if (key && key != 65535)
      bd_user_input(bd, -1, (uint32_t)key);
    char target[32] = "-";
    for (int i = 0; i < 512; i++) {
      BD_EVENT e = {0};
      uint8_t buf[6144];
      int n = bd_read_ext(bd, buf, sizeof(buf), &e);
      if (n < 0 || e.event == BD_EVENT_ERROR || e.event == BD_EVENT_ENCRYPTED)
        return 5;
      if (e.event == BD_EVENT_PLAYLIST) {
        playlist = e.param;
        used = 0;
      }
      if (e.event == BD_EVENT_MENU)
        menu = e.param;
      if (n > 0 && used + (size_t)n <= sizeof(sample)) {
        memcpy(sample + used, buf, n);
        used += n;
      }
      bd_set_scr(bd, bd_tell_time(bd));
      if (!n && (!e.event || e.event == BD_EVENT_IDLE))
        usleep(5000);
      pthread_mutex_lock(&lock);
      // A blank flush can precede the Xlet's first frame. Wait within the
      // existing read budget, but allow later transparent menus to clear.
      if (awaiting_scene && changed && pixels) {
        for (unsigned j = 0; j < width * height; j++)
          if (pixels[j] >> 24) {
            awaiting_scene = 0;
            break;
          }
        if (awaiting_scene)
          changed = 0;
      }
      int ready = changed && !awaiting_scene;
      pthread_mutex_unlock(&lock);
      if (i > 24 && ready && (used >= 61440 || !n))
        break;
    }
    if (playlist >= 0 && !menu && key == 16)
      snprintf(target, sizeof(target), "%05d.MPLS", playlist);
    if (!respond(target, bd_tell_time(bd) / 90, 0))
      break;
  }
  bd_close(bd);
  return 0;
}

int menu(const char *path, int dvd) {
  int rc = dvd ? dvd_menu(path) : bluray_menu(path);
  free(pixels);
  return rc;
}
