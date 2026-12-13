#pragma once

#include <cstdarg>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <ostream>
#include <new>

struct LFConfig {
  uint32_t rate;
  uint32_t max_frames;
  uint32_t channels;
  uint32_t reserved;
};

struct LFEvent {
  uint32_t offset;
  uint32_t id;
  uint32_t kind;
  uint32_t duration;
  double start;
  double target;
};

struct LFBlock {
  uint32_t frames;
  uint32_t silent_in;
  uint32_t count;
  uint32_t reserved;
  const float *input[2];
  float *output[2];
  const LFEvent *events;
};

struct LFDisplay {
  uint64_t sequence;
  uint32_t flags;
  uint32_t silent_out;
  double applied[2];
  double peak;
  uint32_t rate;
  uint32_t frames;
};

struct LFParameter {
  uint32_t id;
  uint32_t unit;
  double minimum;
  double maximum;
  double initial;
};

struct LFSink {
  void *context;
  int32_t (*begin)(void*, uint32_t);
  int32_t (*change)(void*, uint32_t, double);
  int32_t (*end)(void*, uint32_t);
};

struct LFAccess {
  double bounds[4];
  double value;
  double minimum;
  double maximum;
  uint8_t name[128];
  uint8_t description[128];
};

struct LFDraw {
  uint32_t kind;
  uint32_t color;
  uint32_t end_color;
  uint32_t style;
  double x;
  double y;
  double w;
  double h;
  double r;
  double size;
  uint8_t text[128];
};

extern "C" {

int32_t lf_create(const LFConfig *config, void **audio, void **control);

int32_t lf_start(void *audio);

int32_t lf_stop(void *audio);

int32_t lf_reset(void *audio);

int32_t lf_destroy(void *audio, void *control);

int32_t lf_process_host(void *audio, const LFBlock *block, LFDisplay *report);

int32_t lf_process(void *audio, const LFBlock *block, LFDisplay *report);

int32_t lf_read(void *control, double *values, LFDisplay *display);

int32_t lf_load(void *control, const uint8_t *bytes, uint32_t length);

int32_t lf_save(void *control, uint8_t *bytes, uint32_t capacity, uint32_t *written);

int32_t lf_parameter(uint32_t index, LFParameter *out);

int32_t lf_values(void *control, const double *values);

int32_t lf_decode(const uint8_t *bytes, uint32_t length, double *values);

int32_t lf_encode(const double *values, uint8_t *bytes, uint32_t capacity);

double lf_normalized(uint32_t id, double value);

double lf_physical(uint32_t id, double value);

int32_t lf_audio_values(void *audio, double *out);

extern int32_t lf_view_create(void *parent,
                              double scale,
                              uint32_t locale,
                              const LFSink *sink,
                              void **out);

extern void lf_view_rejected(void *view);

extern void lf_view_recall(void *view);

extern int32_t lf_view_destroy(void *view);

extern int32_t lf_view_visible(void *view, bool visible);

extern int32_t lf_view_resize(void *view, uint32_t w, uint32_t h, double scale);

extern int32_t lf_view_sync(void *view, const double *values, const LFDisplay *display);

extern int32_t lf_view_stream(void *view, uint32_t state);

extern void lf_view_watch(void *view, void (*poll)(void*));

extern uint32_t lf_locale();

void *lf_model_create(uint32_t locale, const LFSink *sink);

void lf_model_destroy(void *ptr);

int32_t lf_model_hit(double x, double y);

int32_t lf_model_input(void *ptr, uint32_t kind, int32_t index, double x, double y, bool fine);

int32_t lf_model_sync(void *ptr, const double *v, const LFDisplay *d);

int32_t lf_model_stream(void *ptr, uint32_t state);

int32_t lf_model_access(void *ptr, uint32_t index, LFAccess *out);

int32_t lf_model_scene(void *ptr, const LFDraw **out);

}  // extern "C"
