#include "../native/live_formant.h"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <string_view>

namespace {
#define CHECK(expr)                                                            \
  do {                                                                         \
    if (!(expr)) {                                                             \
      std::fprintf(stderr, "ABI check failed at line %d: %s\n", __LINE__,      \
                   #expr);                                                     \
      std::exit(1);                                                            \
    }                                                                          \
  } while (0)

// A same-size control. Never pass this record to the engine.
struct Reordered {
  uint32_t max_frames, rate, channels, reserved;
};
static_assert(sizeof(Reordered) == sizeof(LFConfig));

template <class Config> void layout() {
#define RECORD(T, label) std::printf("%s %zu %zu", label, sizeof(T), alignof(T))
#define FIELD(T, field) std::printf(" " #field "=%zu", offsetof(T, field))
  RECORD(Config, "LFConfig");
  FIELD(Config, rate);
  FIELD(Config, max_frames);
  FIELD(Config, channels);
  FIELD(Config, reserved);
  std::puts("");
  RECORD(LFEvent, "LFEvent");
  FIELD(LFEvent, offset);
  FIELD(LFEvent, id);
  FIELD(LFEvent, kind);
  FIELD(LFEvent, duration);
  FIELD(LFEvent, start);
  FIELD(LFEvent, target);
  std::puts("");
  RECORD(LFBlock, "LFBlock");
  FIELD(LFBlock, frames);
  FIELD(LFBlock, silent_in);
  FIELD(LFBlock, count);
  FIELD(LFBlock, reserved);
  FIELD(LFBlock, input);
  FIELD(LFBlock, output);
  FIELD(LFBlock, events);
  std::puts("");
  RECORD(LFDisplay, "LFDisplay");
  FIELD(LFDisplay, sequence);
  FIELD(LFDisplay, flags);
  FIELD(LFDisplay, silent_out);
  FIELD(LFDisplay, applied);
  FIELD(LFDisplay, peak);
  FIELD(LFDisplay, rate);
  FIELD(LFDisplay, frames);
  std::puts("");
  RECORD(LFParameter, "LFParameter");
  FIELD(LFParameter, id);
  FIELD(LFParameter, unit);
  FIELD(LFParameter, minimum);
  FIELD(LFParameter, maximum);
  FIELD(LFParameter, initial);
  std::puts("");
  RECORD(LFSink, "LFSink");
  FIELD(LFSink, context);
  FIELD(LFSink, begin);
  FIELD(LFSink, change);
  FIELD(LFSink, end);
  std::puts("");
  RECORD(LFAccess, "LFAccess");
  FIELD(LFAccess, bounds);
  FIELD(LFAccess, value);
  FIELD(LFAccess, minimum);
  FIELD(LFAccess, maximum);
  FIELD(LFAccess, name);
  FIELD(LFAccess, description);
  std::puts("");
  RECORD(LFDraw, "LFDraw");
  FIELD(LFDraw, kind);
  FIELD(LFDraw, color);
  FIELD(LFDraw, end_color);
  FIELD(LFDraw, style);
  FIELD(LFDraw, x);
  FIELD(LFDraw, y);
  FIELD(LFDraw, w);
  FIELD(LFDraw, h);
  FIELD(LFDraw, r);
  FIELD(LFDraw, size);
  FIELD(LFDraw, text);
  std::puts("");
#undef FIELD
#undef RECORD
}

void exercise() {
  LFParameter gain{};
  CHECK(!lf_parameter(3, &gain));
  CHECK(gain.id == 103 && gain.unit == 2 && gain.minimum == -24 &&
        gain.maximum == 6 && gain.initial == 0);
  LFConfig config{48000, 64, 2, 0};
  void *audio = nullptr, *control = nullptr;
  CHECK(!lf_create(&config, &audio, &control) && !lf_start(audio));
  // Check both channels and a sample ramp with distinct endpoints.
  float l[]{.25f, .5f, .75f, .875f, .625f, .125f},
      r[]{-.5f, .125f, -.75f, .25f, -.125f, .5f};
  float x[6]{}, y[6]{};
  LFEvent change{2, 103, 1, 3, -9., -3.};
  LFBlock b{6, 0, 1, 0, {l, r}, {x, y}, &change};
  LFDisplay d{};
  CHECK(!lf_process_host(audio, &b, &d));
  CHECK(d.sequence == 1 && d.flags == 128 && d.silent_out == 0 &&
        d.rate == 48000 && d.frames == 6);
  double peak = 0;
  for (unsigned i = 0; i < 6; i++) {
    // A gain ramp starts at the audible gain (0 dB), even with a different
    // start field.
    double scale = std::pow(10., (i < 2 ? 0. : 2. - i) / 20.);
    CHECK(std::abs(x[i] - l[i] * scale) < 1e-6 &&
          std::abs(y[i] - r[i] * scale) < 1e-6);
    peak = std::max(peak,
                    std::max(std::abs(double(x[i])), std::abs(double(y[i]))));
  }
  CHECK(d.peak == peak);
  std::array<double, 5> values{};
  CHECK(!lf_audio_values(audio, values.data()) && values[3] == -3.);
  CHECK(!lf_stop(audio) && !lf_destroy(audio, control));

  unsigned phase = 0;
  LFSink sink{&phase,
              [](void *v, uint32_t id) -> int32_t {
                CHECK(id == 100 && (*static_cast<unsigned *>(v))++ == 0);
                return 0;
              },
              [](void *v, uint32_t id, double x) -> int32_t {
                CHECK(id == 100 && x == 1. &&
                      (*static_cast<unsigned *>(v))++ == 1);
                return 0;
              },
              [](void *v, uint32_t id) -> int32_t {
                CHECK(id == 100 && (*static_cast<unsigned *>(v))++ == 2);
                return 0;
              }};
  auto model = lf_model_create(0, &sink);
  CHECK(model && !lf_model_input(model, 1, 1, 456., 120., false));
  CHECK(!lf_model_input(model, 2, 1, 524., 120., false));
  CHECK(!lf_model_input(model, 4, 1, 0., 0., false) && phase == 3);
  LFAccess access{};
  CHECK(!lf_model_access(model, 1, &access));
  CHECK(access.minimum == -3. && access.maximum == 3. && access.value == 1. &&
        access.name[0] && access.description[0]);
  const LFDraw *draw = nullptr;
  auto n = lf_model_scene(model, &draw);
  CHECK(draw && n > 0);
  bool text = false;
  for (int i = 0; i < n; ++i)
    text |= draw[i].text[0] && draw[i].size > 0;
  CHECK(text);
  lf_model_destroy(model);
  CHECK(phase == 3);
}
} // namespace
int main(int argc, char **argv) {
  CHECK(argc == 2);
  const std::string_view mode(argv[1]);
  if (mode == "layout")
    layout<LFConfig>();
  else if (mode == "swapped")
    layout<Reordered>();
  else if (mode == "exercise")
    exercise();
  else
    return 2;
}
