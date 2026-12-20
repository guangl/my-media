#include "PlayerBridge.h"
#include <TargetConditionals.h>
#include <dlfcn.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>

// libmpv client ABI 2 and the software render API. Keep the library optional
// so a clean build and AVFoundation playback require no external binaries.
typedef struct {
  int type;
  void *data;
} Param;
struct MMPlayer {
  void *library, *core, *renderer;
  atomic_bool dirty;
  void *(*create)(void);
  int (*initialize)(void *);
  void (*terminate_destroy)(void *);
  int (*set_option_string)(void *, const char *, const char *);
  int (*set_property_string)(void *, const char *, const char *);
  void (*free)(void *);
  int (*get_property)(void *, const char *, int, void *);
  int (*command)(void *, const char **);
  int (*command_async)(void *, uint64_t, const char **);
  int (*render_context_create)(void **, void *, Param *);
  int (*render_context_render)(void *, Param *);
  void (*render_context_free)(void *);
  void (*render_context_set_update_callback)(void *, void (*)(void *), void *);
  uint64_t (*render_context_update)(void *);
  void *(*wait_event)(void *, double);
};

static void redraw(void *ctx) {
  MMPlayer *p = ctx;
  atomic_store(&p->dirty, 1);
}
void mm_destroy(MMPlayer *p) {
  if (!p)
    return;
  if (p->renderer) {
    p->render_context_set_update_callback(p->renderer, NULL, NULL);
    p->render_context_free(p->renderer);
  }
  if (p->core)
    p->terminate_destroy(p->core);
  // macOS frameworks used by codecs cannot safely be unloaded.
  if (p->library)
    dlclose(p->library); // RTLD_NODELETE keeps the image mapped.
  free(p);
}
MMPlayer *mm_create(const char *path, int mute) {
  MMPlayer *p = calloc(1, sizeof(*p));
  if (!p)
    return NULL;
  atomic_init(&p->dirty, 0);
#if TARGET_OS_IOS
  // Statically linked SwiftPM frameworks need direct references so that
  // dead stripping cannot discard the entry points used by the bridge.
  extern unsigned long mpv_client_api_version(void);
  if ((mpv_client_api_version() >> 16) != 2)
    goto fail;
#define SYM(f) do { extern __typeof__(*p->f) mpv_##f; p->f = mpv_##f; } while (0)
#else
  p->library = dlopen(path, RTLD_NOW | RTLD_LOCAL | RTLD_NODELETE);
  if (!p->library)
    goto fail;
  unsigned long (*version)(void) = dlsym(p->library, "mpv_client_api_version");
  if (!version || (version() >> 16) != 2)
    goto fail;
#define SYM(f)                                                                 \
  if (!(p->f = dlsym(p->library, "mpv_" #f)))                                  \
  goto fail
#endif
  SYM(create);
  SYM(initialize);
  SYM(terminate_destroy);
  SYM(set_option_string);
  SYM(set_property_string);
  SYM(get_property);
  SYM(free);
  SYM(command);
  SYM(command_async);
  SYM(wait_event);
  SYM(render_context_create);
  SYM(render_context_render);
  SYM(render_context_free);
  SYM(render_context_set_update_callback);
  SYM(render_context_update);
  p->core = p->create();
  if (!p->core)
    goto fail;
#define OPT(k, v) p->set_option_string(p->core, k, v)
  OPT("config", "no");
  OPT("vo", "libmpv");
  OPT("hwdec", "videotoolbox-copy");
  OPT("load-scripts", "no");
#if TARGET_OS_OSX
  // load-scripts only covers user scripts. The native controls replace mpv's
  // built-in Lua overlays, whose JIT cannot run in a hardened Mac process.
  OPT("osc", "no");
  OPT("ytdl", "no");
  OPT("load-auto-profiles", "no");
  OPT("load-commands", "no");
  OPT("load-console", "no");
  OPT("load-context-menu", "no");
  OPT("load-positioning", "no");
  OPT("load-select", "no");
  OPT("load-stats-overlay", "no");
#endif
  OPT("keep-open", "yes");
  OPT("cache", "yes");
  OPT("network-timeout", "8");
  OPT("osd-level", "0");
  if (mute)
    OPT("ao", "null");
  if (p->initialize(p->core) < 0)
    goto fail;
  Param params[] = {{1, "sw"}, {0, NULL}};
  if (p->render_context_create(&p->renderer, p->core, params) < 0)
    goto fail;
  p->render_context_set_update_callback(p->renderer, redraw, p);
  return p;
fail:
  mm_destroy(p);
  return NULL;
}
static int command(MMPlayer *p, const char **args) {
  return p->command_async(p->core, 0, args);
}
int mm_caption(MMPlayer *p, const char *path) {
  if (path)
    return p->command(p->core, (const char *[]){"sub-add", path, "select", NULL});
  return p->command(p->core, (const char *[]){"sub-remove", NULL});
}
// Use the command array, so colons in HTTP addresses are not list separators.
int mm_audio_file(MMPlayer *p, const char *url) {
  return p->command(p->core, (const char *[]){"change-list", "audio-files",
                                              url ? "append" : "clr",
                                              url ? url : "", NULL});
}
int mm_open(MMPlayer *p, const char *url, double start) {
  char value[48];
  snprintf(value, sizeof(value), "%.6f", start);
  mm_set(p, "start", value);
  return command(p, (const char *[]){"loadfile", url, "replace", NULL});
}
void mm_set(MMPlayer *p, const char *name, const char *value) {
  p->set_property_string(p->core, name, value);
}
int mm_text(MMPlayer *p, const char *name, char *buffer, int size) {
  char *value = NULL;
  if (size < 1 || p->get_property(p->core, name, 1, &value) < 0 || !value)
    return 0;
  int length = snprintf(buffer, size, "%s", value);
  p->free(value);
  return length > 0 && length < size;
}
double mm_get(MMPlayer *p, const char *name) {
  double value;
  return p->get_property(p->core, name, 5, &value) >= 0 ? value : -1;
}
void mm_seek(MMPlayer *p, double time) {
  char value[48];
  snprintf(value, sizeof(value), "%.6f", time);
  command(p, (const char *[]){"seek", value, "absolute+exact", NULL});
}
void mm_step(MMPlayer *p, int direction) {
  command(p, (const char *[]){direction < 0 ? "frame-back-step" : "frame-step",
                              NULL});
}
int mm_dirty(MMPlayer *p) {
  for (int i = 0; i < 32; i++) {
    const int *event = p->wait_event(p->core, 0);
    if (!event || !*event)
      break;
  }
  return atomic_exchange(&p->dirty, 0) &&
         (p->render_context_update(p->renderer) & 1);
}
int mm_render(MMPlayer *p, int w, int h, int wide, void *buffer) {
  int size[] = {w, h}, wait = 0;
  size_t stride = (size_t)w * (wide ? 8 : 4);
  Param params[] = {{17, size},   {18, wide ? "rgba64le" : "rgb0"}, {19, &stride},
                    {20, buffer}, {12, &wait},  {0, NULL}};
  return p->render_context_render(p->renderer, params);
}
