#pragma once
#include <stdint.h>
typedef struct MMPlayer MMPlayer;
MMPlayer *mm_create(int mute);
void mm_destroy(MMPlayer *p);
int mm_caption(MMPlayer *p, const char *path);
int mm_audio_file(MMPlayer *p, const char *url);
int mm_open(MMPlayer *p, const char *url, double start);
void mm_set(MMPlayer *p, const char *name, const char *value);
int mm_text(MMPlayer *p, const char *name, char *buffer, int size);
double mm_get(MMPlayer *p, const char *name);
void mm_seek(MMPlayer *p, double time);
void mm_step(MMPlayer *p, int direction);
int mm_take_error(MMPlayer *p);
int mm_dirty(MMPlayer *p);
int mm_render(MMPlayer *p, int width, int height, int wide, void *buffer);
