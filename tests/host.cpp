// Load the packaged images. No global installation or audio device is needed.
#ifdef __APPLE__
#import <AppKit/AppKit.h>
#import <AudioToolbox/AUCocoaUIView.h>
#import <AudioToolbox/AudioToolbox.h>
#include <dlfcn.h>
#include <future>
#include <pthread.h>
#include <unistd.h>
// Exercise the embedded model without opening a window or posting input events.
// Only the three properties read by the view. Never enqueue an AppKit event.
@interface HostInput : NSObject
@property unsigned short keyCode;
@property NSEventModifierFlags modifierFlags;
@property NSPoint locationInWindow;
@end
@implementation HostInput
@end
@interface NSView (HostTest)
- (void)lost:(NSNotification *)note;
- (NSTimer *)timer;
- (void)emit:(uint32_t)action event:(NSEvent *)event value:(double)value;
@end
static bool statusIs(NSView *panel, NSString *en, NSString *ja) {
  // Fire the scheduled callback synchronously, even when the run loop is idle.
  if (!panel.timer.valid)
    return false;
  [panel.timer fire];
  NSString *s = [panel.subviews[10] accessibilityLabel];
  return [s isEqualToString:en] || [s isEqualToString:ja];
}
#else
#define NOMINMAX
#include <windows.h>
bool initializeWindowsProbe();
#endif
extern "C" void monitorRender(bool enable);
extern "C" unsigned renderCalls();
#include "../native/live_formant.h"
#include "clap/clap.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstdataexchange.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string>
#include <vector>

#define CHECK(expr)                                                            \
  do {                                                                         \
    if (!(expr)) {                                                             \
      std::fprintf(stderr, "FAIL line %d: %s\n", __LINE__, #expr);             \
      std::exit(1);                                                            \
    }                                                                          \
  } while (0)
namespace {
int failures = 0;
void expect(bool result, int line, const char *expr) {
  if (!result) {
    ++failures;
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
  }
}
#define EXPECT(expr) expect(bool(expr), __LINE__, #expr)
void probeControl() {
#ifdef __APPLE__
  // Keep the allocation visible to the optimizer. Check each counter class.
  void *(*volatile allocate)(size_t) = std::malloc;
  pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
  monitorRender(true);
  auto p = allocate(64);
  std::free(p);
  pthread_mutex_lock(&lock);
  pthread_mutex_unlock(&lock);
  usleep(1);
  static_cast<void>(write(-1, "", 0));
  monitorRender(false);
  pthread_mutex_destroy(&lock);
#else
  // Run before loading the plugin or creating any host windows.
  std::fputs("Starting Windows render probe\n", stderr);
  CHECK(initializeWindowsProbe());
  std::fputs("Running Windows probe controls\n", stderr);
  SRWLOCK lock = SRWLOCK_INIT;
  auto file =
      CreateFileW(L"NUL", GENERIC_WRITE, FILE_SHARE_WRITE | FILE_SHARE_READ,
                  nullptr, OPEN_EXISTING, 0, nullptr);
  CHECK(file != INVALID_HANDLE_VALUE);
  auto heap = GetProcessHeap();
  DWORD written = 0;
  monitorRender(true);
  auto p = HeapAlloc(heap, 0, 64);
  CHECK(p && HeapFree(heap, 0, p));
  AcquireSRWLockExclusive(&lock);
  ReleaseSRWLockExclusive(&lock);
  Sleep(0);
  CHECK(WriteFile(file, "x", 1, &written, nullptr));
  monitorRender(false);
  CHECK(CloseHandle(file));
#endif
  CHECK(renderCalls() == 31);
}
// Prove that the detector sees allocations from each loaded image.
template <class Call> auto prepare(Call call) {
  monitorRender(true);
  auto result = call();
  monitorRender(false);
  CHECK((renderCalls() & 1u) != 0);
  return result;
}
template <class Call> auto measured(Call call) {
  monitorRender(true);
  auto result = call();
  monitorRender(false);
  auto bits = renderCalls();
  if (bits)
    std::fprintf(stderr, "Unexpected render calls (bit mask %u)\n", bits);
  CHECK(bits == 0);
  return result;
}
using namespace Steinberg;
using namespace Steinberg::Vst;
constexpr int frames = 64;
constexpr std::array<double, 5> unsupported = {
    8000., 32000., 192000., 48000.5, std::numeric_limits<double>::quiet_NaN()};
using Samples = std::array<float, frames>;
struct Buffers {
  Samples x{}, y{};
  float *in = x.data(), *out = y.data();
  void source(int block) {
    for (int i = 0; i < frames; ++i) {
      double t = (block * frames + i) * 6.283185307179586 / 48000.;
      x[i] =
          float(.1 * sin(120 * t) + .19 * sin(600 * t) + .11 * sin(1800 * t));
    }
  }
  void checkTone() {
    double in = 0, out = 0;
    for (int i = 0; i < frames; i++) {
      CHECK(std::isfinite(y[i]));
      in += x[i] * x[i];
      out += y[i] * y[i];
    }
    CHECK(out > 1e-8);
    double gain = std::sqrt(out / in), difference = 0;
    for (int i = 0; i < frames; i++)
      difference += std::pow(y[i] - x[i] * gain, 2);
    CHECK(difference > out * 0.001);
  }
  void check(double scale) {
    for (int i = 0; i < frames; i++)
      CHECK(std::abs(y[i] - x[i] * scale) < 0.000002);
  }
};
struct Module {
  std::string path;
#ifdef __APPLE__
  void *handle;
  NSView *parent;
  inline static const auto type = kPlatformTypeNSView;
  Module(std::string name) : path(name) {
    handle = dlopen((path + "/Contents/MacOS/Live Formant").c_str(),
                    RTLD_NOW | RTLD_LOCAL);
    if (!handle)
      std::fprintf(stderr, "%s\n", dlerror());
    parent = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 760, 488)];
    CHECK(handle);
  }
  void *native() { return (__bridge void *)parent; }
  void *symbol(const char *name) {
    auto p = dlsym(handle, name);
    CHECK(p);
    return p;
  }
  void verify(NSView *container = nil) {
    if (!container)
      container = parent;
    CHECK(container.subviews.count == 1);
    NSScrollView *scroll = (NSScrollView *)container.subviews[0];
    NSView *panel = scroll.documentView;
    CHECK(panel.subviews.count == 11);
    CHECK(panel.frame.size.width == 760 && panel.frame.size.height == 488);
    CHECK([panel.subviews[1] accessibilityLabel].length > 0);
    auto rep = [panel bitmapImageRepForCachingDisplayInRect:panel.bounds];
    [panel cacheDisplayInRect:panel.bounds toBitmapImageRep:rep];
    CHECK(rep.pixelsWide >= 760);
    if (auto dir = std::getenv("LF_CAPTURE")) {
      NSString *file = [NSString
          stringWithFormat:@"%s/%@.png", dir,
                           [[NSString stringWithUTF8String:path.c_str()]
                               pathExtension]];
      CHECK(
          [[rep representationUsingType:NSBitmapImageFileTypePNG
                             properties:@{}] writeToFile:file atomically:YES]);
    }
  }
#else
  HMODULE handle;
  HWND parent;
  inline static const auto type = kPlatformTypeHWND;
  Module(std::string name) : path(name) {
    handle = LoadLibraryA(path.c_str());
    CHECK(handle);
    parent =
        CreateWindowExW(0, L"STATIC", L"Host", WS_POPUP, 0, 0, 760, 488,
                        nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
    CHECK(parent);
  }
  ~Module() { DestroyWindow(parent); }
  void *native() { return parent; }
  void *symbol(const char *name) {
    auto p = GetProcAddress(handle, name);
    CHECK(p);
    return reinterpret_cast<void *>(p);
  }
  void verify() {
    auto view = GetWindow(parent, GW_CHILD);
    CHECK(view);
    SendMessageW(view, WM_PAINT, 0, 0);
  }
#endif
};

// Offline callback timings. Setup, signal generation, output verification and
// teardown stay outside the interval. Each format drives the same test signal.
constexpr std::array<double, 5> settings{3., -3., 4., -3., 0.};
struct Timing {
  unsigned rate, channels, n;
  std::array<float, 512> left{}, right{}, x{}, y{};
  float *input[2]{left.data(), right.data()};
  float *output[2]{x.data(), y.data()};

  template <class Render> void measure(const char *format, Render render) {
    using Clock = std::chrono::steady_clock;
    std::array<double, 1000> times;
    unsigned late = 0;
    const double budget = 1.e6 * n / rate;
    for (unsigned call = 0; call < times.size() + 100; ++call) {
      for (unsigned i = 0; i < n; ++i) {
        double t = (call * n + i) * 6.283185307179586 / rate;
        left[i] =
            float(.1 * sin(120 * t) + .19 * sin(600 * t) + .11 * sin(1800 * t));
        right[i] = -left[i];
        x[i] = y[i] = std::numeric_limits<float>::quiet_NaN();
      }
      auto begin = Clock::now();
      auto ok = render();
      auto us = std::chrono::duration<double, std::micro>(Clock::now() - begin)
                    .count();
      CHECK(ok);
      for (unsigned c = 0; c < channels; ++c) {
        bool audible = false, changed = false;
        for (unsigned i = 0; i < n; ++i) {
          const auto v = output[c][i];
          CHECK(std::isfinite(v));
          audible |= std::abs(v) > 1.e-6f;
          changed |= std::abs(v - input[c][i]) > 1.e-6f;
        }
        CHECK(audible && (call < 100 || changed));
      }
      if (call >= 100) {
        times[call - 100] = us;
        late += us >= budget;
      }
    }
    std::sort(times.begin(), times.end());
    std::printf("%s,%u,%u,%u,%.3f,%.3f,%.3f,%.3f,%u\n", format, rate, channels,
                n, (times[499] + times[500]) / 2, times[989], times.back(),
                budget, late);
  }
};

template <class Run> void benchmark(Run run) {
  if (!std::getenv("LF_BENCH"))
    return;
  std::puts(
      "format,rate,channels,frames,median_us,p99_us,max_us,budget_us,overruns");
  for (unsigned rate : {44100u, 48000u, 88200u, 96000u})
    for (unsigned channels : {1u, 2u})
      for (unsigned n : {32u, 64u, 128u, 256u, 512u}) {
        Timing timing{rate, channels, n};
        run(timing);
      }
}

// Read the packaged CLAP extension tables as a host would before activation.
void checkClapPorts(const clap_plugin_t *p,
                    const clap_plugin_audio_ports_config_t *config) {
  auto ports = static_cast<const clap_plugin_audio_ports_t *>(
      p->get_extension(p, CLAP_EXT_AUDIO_PORTS));
  CHECK(ports && config->count(p) == 2);
  clap_audio_ports_config_t layout{};
  CHECK(!config->get(p, 2, &layout) && !config->get(p, 0, nullptr));
  CHECK(!config->select(p, 0));
  for (unsigned n : {2u, 1u}) {
    CHECK(config->get(p, n - 1, &layout) && layout.id == n);
    CHECK(!std::strcmp(layout.name, n == 1 ? "Mono" : "Stereo"));
    const char *type = n == 1 ? CLAP_PORT_MONO : CLAP_PORT_STEREO;
    CHECK(layout.has_main_input && layout.has_main_output &&
          layout.input_port_count == 1 && layout.output_port_count == 1 &&
          layout.main_input_channel_count == n &&
          layout.main_output_channel_count == n &&
          !std::strcmp(layout.main_input_port_type, type) &&
          !std::strcmp(layout.main_output_port_type, type));
    CHECK(config->select(p, n));
    for (bool input : {true, false}) {
      clap_audio_port_info_t info{};
      CHECK(ports->count(p, input) == 1);
      CHECK(!ports->get(p, 1, input, &info) &&
            !ports->get(p, 0, input, nullptr));
      CHECK(ports->get(p, 0, input, &info) && info.id == 0 &&
            info.channel_count == n && info.in_place_pair == 0 &&
            (info.flags & CLAP_AUDIO_PORT_IS_MAIN) &&
            !std::strcmp(info.port_type, type) &&
            !std::strcmp(info.name, input ? "Input" : "Output"));
    }
  }
}

void checkClapParams(const clap_plugin_t *p,
                     const clap_plugin_params_t *params) {
  struct Parameter {
    const char *name;
    double low, high;
    const char *text;
  };
  const Parameter expected[] = {{"Formant 1", -3, 3, "3.00 st"},
                                {"Formant 2", -3, 3, "3.00 st"},
                                {"Brightness", -6, 6, "6.00 dB"},
                                {"Output gain", -24, 6, "6.00 dB"},
                                {"Bypass", 0, 1, "On"}};
  clap_param_info_t info{};
  char text[32]{};
  double value = 0;
  for (unsigned i = 0; i < 5; ++i) {
    auto &spec = expected[i];
    CHECK(params->get_info(p, i, &info) && info.id == 100 + i &&
          !std::strcmp(info.name, spec.name) && info.min_value == spec.low &&
          info.max_value == spec.high && info.default_value == 0);
    CHECK(info.flags & CLAP_PARAM_IS_AUTOMATABLE);
    CHECK(bool(info.flags & CLAP_PARAM_IS_BYPASS) == (i == 4));
    CHECK(bool(info.flags & CLAP_PARAM_IS_STEPPED) == (i == 4));
    CHECK(params->get_value(p, info.id, &value) && value == 0);
    CHECK(params->value_to_text(p, info.id, spec.high, text, sizeof(text)));
    CHECK(!std::strcmp(text, spec.text));
    CHECK(params->text_to_value(p, info.id, text, &value) &&
          value == spec.high);
    CHECK(
        !params->value_to_text(p, info.id, spec.high, text,
                               static_cast<uint32_t>(std::strlen(spec.text))));
  }
  CHECK(params->value_to_text(p, 104, 0, text, sizeof(text)) &&
        !std::strcmp(text, "Off"));
  CHECK(params->text_to_value(p, 104, " Off ", &value) && value == 0);
  CHECK(params->text_to_value(p, 103, " -80 dB ", &value) && value == -24);
  for (const char *bad : {"NaN", "2 st", "\xff", ""}) {
    CHECK(!params->text_to_value(p, 103, bad, &value) && value == -24);
  }
  CHECK(!params->get_info(p, 5, &info) && !params->get_info(p, 0, nullptr));
  CHECK(!params->get_value(p, 99, &value) &&
        !params->get_value(p, 100, nullptr));
  CHECK(!params->value_to_text(p, 99, 0, text, sizeof(text)));
  CHECK(!params->value_to_text(p, 100, NAN, text, sizeof(text)));
  CHECK(!params->text_to_value(p, 99, "0", &value));
  CHECK(!params->text_to_value(p, 100, nullptr, &value));
}

void checkClapGui(const clap_plugin_t *p, const clap_plugin_gui_t *gui,
                  const clap_window_t &parent) {
  const char *api = nullptr;
  bool floating = true;
  CHECK(!gui->get_preferred_api(p, nullptr, &floating));
  CHECK(gui->get_preferred_api(p, &api, &floating) && !floating &&
        !std::strcmp(api, parent.api));
  CHECK(!gui->create(p, api, true) && gui->create(p, api, false));
  CHECK(!gui->create(p, api, false) && !gui->show(p));
  uint32_t w = 0, h = 0;
  CHECK(!gui->set_scale(p, 0) && !gui->get_size(p, &w, nullptr));
  CHECK(gui->get_size(p, &w, &h) && w == 760 && h == 488);
  CHECK(!gui->set_size(p, w + 1, h) && gui->set_size(p, w, h));
  clap_gui_resize_hints_t hints{};
  CHECK(!gui->can_resize(p) && !gui->get_resize_hints(p, &hints));
  w = h = 1;
  CHECK(gui->adjust_size(p, &w, &h) && w == 760 && h == 488);
  auto bad = parent;
  bad.api = "unsupported";
  CHECK(!gui->set_parent(p, &bad) && !gui->set_parent(p, nullptr));
  bad = parent;
  bad.ptr = nullptr;
  CHECK(!gui->set_parent(p, &bad));
  CHECK(!gui->set_transient(p, &parent));
  gui->suggest_title(p, "Host");
  CHECK(gui->set_parent(p, &parent) && !gui->set_parent(p, &parent));
  CHECK(gui->show(p));
}

struct ClapNotifications {
  unsigned flush = 0, rescan = 0;
  static const void *extension(const clap_host_t *, const char *id) {
    static const clap_host_params_t params{
        [](const clap_host_t *h, clap_param_rescan_flags flags) {
          EXPECT(flags == CLAP_PARAM_RESCAN_VALUES);
          ++static_cast<ClapNotifications *>(h->host_data)->rescan;
        },
        nullptr,
        [](const clap_host_t *h) {
          ++static_cast<ClapNotifications *>(h->host_data)->flush;
        }};
    return !std::strcmp(id, CLAP_EXT_PARAMS) ? &params : nullptr;
  }
};

void checkClapEvents(const clap_plugin_t *p, const clap_plugin_params_t *params,
                     clap_process_t block, Buffers &buf,
                     clap_event_param_value_t event) {
  // Ignore unsupported targets and keep the last global value at each time.
  event.param_id = 103;
  event.value = -12;
  event.header.time = 0;
  std::array<clap_event_param_value_t, 7> batch;
  batch.fill(event);
  batch[0].header.space_id = 1;
  batch[1].key = 60;
  batch[2].param_id = 99;
  batch[3].value = NAN;
  batch[5].header.time = batch[6].header.time = frames - 1;
  batch[5].value = 6;
  batch[6].value = -3;
  clap_input_events_t list{
      &batch, [](auto) -> uint32_t { return 4; },
      [](const clap_input_events_t *s,
         uint32_t i) -> const clap_event_header_t * {
        return &(*static_cast<decltype(batch) *>(s->ctx))[i].header;
      }};
  block.in_events = &list;
  auto render = [&] { return p->process(p, &block); };
  auto rejected = [&] {
    buf.y.fill(.5f);
    CHECK(render() == CLAP_PROCESS_ERROR && buf.y == Samples{});
  };
  double value;
  buf.x.fill(.25f);
  CHECK(render() == CLAP_PROCESS_CONTINUE);
  CHECK(params->get_value(p, 103, &value) && value == -6);
  buf.check(pow(10., -6. / 20));
  list.size = [](auto) -> uint32_t { return 7; };
  batch[6].header.time = frames;
  rejected();
  batch[6].header.time = 1;
  rejected();
  CHECK(params->get_value(p, 103, &value) && value == -6);
  batch[6].header.time = frames - 1;
  CHECK(render() == CLAP_PROCESS_CONTINUE);
  CHECK(params->get_value(p, 103, &value) && value == -3);
  CHECK(buf.y.front() > buf.y[frames - 2] && buf.y[frames - 2] > 0);
  CHECK(buf.y.back() > buf.y[frames - 2]);
  list.get = [](auto, uint32_t) -> const clap_event_header_t * {
    return nullptr;
  };
  rejected();
  list.get = nullptr;
  rejected();
  block.in_events = nullptr;
  block.audio_inputs = nullptr;
  rejected();
  CHECK(p->process(p, nullptr) == CLAP_PROCESS_ERROR);
}

void checkClapSleep(const clap_plugin_t *p, clap_process_t block,
                    Buffers &buf) {
  auto tail = static_cast<const clap_plugin_tail_t *>(
      p->get_extension(p, CLAP_EXT_TAIL));
  CHECK(tail && tail->get(p) == 1536);
  buf.x.fill(0);
  buf.y.fill(.5f);
  p->reset(p);
  unsigned quiet = 0;
  for (;;) {
    auto status = p->process(p, &block);
    quiet += frames;
    CHECK(buf.y == Samples{} && block.audio_outputs->constant_mask == 1);
    if (status == CLAP_PROCESS_SLEEP)
      break;
    CHECK(status == CLAP_PROCESS_CONTINUE && quiet < 48000);
  }
  CHECK(quiet >= tail->get(p));
  buf.x.fill(.25f);
  CHECK(p->process(p, &block) == CLAP_PROCESS_CONTINUE);
  CHECK(block.audio_outputs->constant_mask == 0 && buf.y == buf.x);
}

#ifdef __APPLE__
void checkClapBacklog(const clap_plugin_t *p,
                      const clap_plugin_params_t *params, NSView *panel,
                      const ClapNotifications &notifications) {
  // With no flushes, the gesture must retain its last value and end together.
  NSView *item = panel.subviews[5];
  [item emit:1 event:nil value:0];
  for (int i = 0; i < 270; ++i)
    [item emit:12 event:nil value:(i % 2 ? .1 : -.1)];
  [item emit:12 event:nil value:1.5];
  [item emit:4 event:nil value:0];
  [item accessibilityPerformIncrement];
  unsigned before = notifications.flush;
  CHECK(statusIs(panel, @"Edit rejected · Try again",
                 @"編集できません · 再操作してください"));
  CHECK(notifications.flush > before);
  struct Output {
    unsigned count = 0;
    double last = 0;
  } received;
  clap_output_events_t sink{
      &received,
      [](const clap_output_events_t *s, const clap_event_header_t *h) {
        auto &events = *static_cast<Output *>(s->ctx);
        if (events.count == 0 || events.count == 255) {
          CHECK(h->type == (events.count ? CLAP_EVENT_PARAM_GESTURE_END
                                         : CLAP_EVENT_PARAM_GESTURE_BEGIN));
          CHECK(reinterpret_cast<const clap_event_param_gesture_t *>(h)
                    ->param_id == 102);
        } else {
          CHECK(h->type == CLAP_EVENT_PARAM_VALUE);
          auto value = reinterpret_cast<const clap_event_param_value_t *>(h);
          CHECK(value->param_id == 102);
          events.last = value->value;
        }
        ++events.count;
        return true;
      }};
  params->flush(p, nullptr, &sink);
  double value;
  CHECK(received.count == 256 && received.last == 1.5 &&
        params->get_value(p, 102, &value) && value == received.last);
}
#endif

void testClap(Module &m) {
  auto entry = static_cast<const clap_plugin_entry_t *>(m.symbol("clap_entry"));
  CHECK(entry->init(m.path.c_str()));
  auto f = static_cast<const clap_plugin_factory_t *>(
      entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
  CHECK(f && f->get_plugin_count(f) == 1);
  CHECK(!entry->get_factory("missing") && !f->get_plugin_descriptor(f, 1));
  ClapNotifications notifications;
  clap_host_t host{CLAP_VERSION,
                   &notifications,
                   "Test",
                   "semnil",
                   "",
                   "1",
                   ClapNotifications::extension,
                   [](auto) {},
                   [](auto) {},
                   [](auto) {}};
  auto id = f->get_plugin_descriptor(f, 0)->id;
  auto old = host;
  old.clap_version.major = 0;
  CHECK(!f->create_plugin(f, &old, id) &&
        !f->create_plugin(f, &host, "missing"));
  auto p = f->create_plugin(f, &host, id);
  CHECK(p && p->init(p));
  auto ports = static_cast<const clap_plugin_audio_ports_config_t *>(
      p->get_extension(p, CLAP_EXT_AUDIO_PORTS_CONFIG));
  auto params = static_cast<const clap_plugin_params_t *>(
      p->get_extension(p, CLAP_EXT_PARAMS));
  auto state = static_cast<const clap_plugin_state_t *>(
      p->get_extension(p, CLAP_EXT_STATE));
  auto gui =
      static_cast<const clap_plugin_gui_t *>(p->get_extension(p, CLAP_EXT_GUI));
  auto latency = static_cast<const clap_plugin_latency_t *>(
      p->get_extension(p, CLAP_EXT_LATENCY));
  CHECK(ports && ports->select(p, 1) && params && params->count(p) == 5 &&
        state && gui && latency);
  p->on_main_thread(p);
  CHECK(!p->get_extension(p, "missing"));
  checkClapPorts(p, ports);
  checkClapParams(p, params);
  CHECK(!p->start_processing(p) && !p->activate(p, 48000, 0, frames));
  CHECK(!p->activate(p, 48000, 1, UINT32_MAX));
  for (double rate : unsupported)
    CHECK(!p->activate(p, rate, 1, frames));
  CHECK(prepare([&] { return p->activate(p, 48000, 1, frames); }) &&
        latency->get(p) == 0);
  CHECK(!ports->select(p, 2));
  clap_event_param_value_t event{
      {sizeof(event), 0, 0, CLAP_EVENT_PARAM_VALUE, 0},
      103,
      nullptr,
      -1,
      -1,
      -1,
      -1,
      -6.};
  clap_input_events_t events{&event, [](auto) -> uint32_t { return 1; },
                             [](const clap_input_events_t *list,
                                uint32_t) -> const clap_event_header_t * {
                               return (const clap_event_header_t *)list->ctx;
                             }};
  clap_output_events_t sink{nullptr, [](auto, auto) { return true; }};
  params->flush(p, &events, &sink);
  double x = 0;
  CHECK(params->get_value(p, 103, &x) && x == -6.);
  std::vector<unsigned char> bytes;
  clap_ostream_t stream{
      &bytes,
      [](const clap_ostream_t *io, const void *data, uint64_t n) -> int64_t {
        auto &b = *static_cast<std::vector<unsigned char> *>(io->ctx);
        n = std::min<uint64_t>(3, n);
        auto src = (const unsigned char *)data;
        b.insert(b.end(), src, src + n);
        return n;
      }};
  CHECK(state->save(p, &stream) && bytes.size() == 68);
  event.value = 0;
  params->flush(p, &events, &sink);
  clap_istream_t reader{
      &bytes, [](const clap_istream_t *io, void *data, uint64_t n) -> int64_t {
        auto &b = *static_cast<std::vector<unsigned char> *>(io->ctx);
        n = std::min<uint64_t>({4, n, b.size()});
        if (n)
          std::memcpy(data, b.data(), n);
        b.erase(b.begin(), b.begin() + n);
        return n;
      }};
  clap_ostream_t stalled{
      nullptr, [](auto, const void *, uint64_t) -> int64_t { return 0; }};
  clap_istream_t failed{nullptr,
                        [](auto, void *, uint64_t) -> int64_t { return -1; }};
  CHECK(!state->save(p, nullptr) && !state->save(p, &stalled));
  CHECK(!state->load(p, nullptr) && !state->load(p, &failed) &&
        !notifications.rescan);
  CHECK(state->load(p, &reader) && notifications.rescan == 1);
  CHECK(p->start_processing(p) && !p->start_processing(p));
  Buffers buf;
  clap_audio_buffer_t in{&buf.in, nullptr, 1, 0, 0},
      out{&buf.out, nullptr, 1, 0, 0};
  clap_process_t block{};
  block.frames_count = frames;
  block.audio_inputs = &in;
  block.audio_outputs = &out;
  block.audio_inputs_count = block.audio_outputs_count = 1;
  block.out_events = &sink;
  block.steady_time = -1;
  for (int i = 0; i < 16; i++) {
    buf.source(i);
    CHECK(measured([&] { return p->process(p, &block); }) ==
          CLAP_PROCESS_CONTINUE);
    buf.check(pow(10., -6. / 20));
  }
  checkClapEvents(p, params, block, buf, event);
  event.param_id = 100;
  event.value = 3;
  block.in_events = &events;
  for (int i = 16; i < 80; ++i) {
    buf.source(i);
    CHECK(measured([&] { return p->process(p, &block); }) ==
          CLAP_PROCESS_CONTINUE);
    block.in_events = nullptr;
  }
  buf.checkTone();
  event.param_id = 104;
  event.value = 1;
  event.header.time = 11;
  block.in_events = &events;
  for (int i = 16; i < 24; i++) {
    buf.source(i);
    CHECK(measured([&] { return p->process(p, &block); }) ==
          CLAP_PROCESS_CONTINUE);
    block.in_events = nullptr;
  }
  buf.check(1.);
  checkClapSleep(p, block, buf);
  for (int i = 0; i < 2; ++i) {
    clap_window_t w{};
    w.ptr = m.native();
#ifdef __APPLE__
    w.api = CLAP_WINDOW_API_COCOA;
#else
    w.api = CLAP_WINDOW_API_WIN32;
#endif
    checkClapGui(p, gui, w);
    m.verify();
#ifdef __APPLE__
    NSScrollView *scroll = (NSScrollView *)m.parent.subviews[0];
    NSView *panel = scroll.documentView;
    if (i == 0) {
      buf.source(1);
      buf.x[1] = std::numeric_limits<float>::quiet_NaN();
      CHECK(measured([&] { return p->process(p, &block); }) ==
            CLAP_PROCESS_CONTINUE);
      CHECK(statusIs(panel, @"Input error · Check source",
                     @"入力異常 · 音源を確認"));
      p->reset(p);
      EXPECT(statusIs(panel, @"No display data", @"表示データなし"));
      p->stop_processing(p);
      CHECK(statusIs(panel, @"Standby", @"待機中"));
      CHECK(p->start_processing(p));
      p->stop_processing(p);
      EXPECT(statusIs(panel, @"Standby", @"待機中"));
      CHECK(p->start_processing(p));
    }
    CHECK([panel.subviews[5] accessibilityPerformIncrement]);
    unsigned sent = 0;
    clap_output_events_t counter{&sent,
                                 [](const clap_output_events_t *s, auto) {
                                   ++*static_cast<unsigned *>(s->ctx);
                                   return true;
                                 }};
    auto bad = event;
    bad.header.size = sizeof(clap_event_header_t);
    auto list = events;
    list.ctx = &bad;
    if (i == 0) {
      block.in_events = &list;
      block.out_events = &counter;
      buf.y.fill(.5f);
      EXPECT(p->process(p, &block) == CLAP_PROCESS_ERROR);
      EXPECT(buf.y == Samples{} && sent == 0);
      block.in_events = nullptr;
      block.out_events = &sink;
    } else {
      params->flush(p, &list, &counter);
      EXPECT(sent == 0);
    }
    params->flush(p, nullptr, &counter);
    EXPECT(sent == 3);
    EXPECT(params->get_value(p, 102, &x) && std::abs(x - .1 * (i + 1)) < 1e-6);
    if (i == 1) {
      CHECK(state->save(p, &stream));
      CHECK([panel.subviews[5] accessibilityPerformIncrement]);
      unsigned limit = 1;
      clap_output_events_t full{
          &limit, [](const clap_output_events_t *s, auto h) {
            auto &n = *static_cast<unsigned *>(s->ctx);
            if (!n)
              return false;
            CHECK(h->type == CLAP_EVENT_PARAM_GESTURE_BEGIN);
            --n;
            return true;
          }};
      params->flush(p, nullptr, &full);
      CHECK(!limit && state->load(p, &reader));
      sent = 0;
      clap_output_events_t endOnly{
          &sent, [](const clap_output_events_t *s, auto h) {
            EXPECT(h->type == CLAP_EVENT_PARAM_GESTURE_END);
            ++*static_cast<unsigned *>(s->ctx);
            return true;
          }};
      params->flush(p, nullptr, &endOnly);
      EXPECT(sent == 1 && params->get_value(p, 102, &x) &&
             std::abs(x - .2) < 1e-6);
      checkClapBacklog(p, params, panel, notifications);
    } else {
      EXPECT(statusIs(panel, @"No display data", @"表示データなし"));
      CHECK(!state->load(p, &reader));
      CHECK(statusIs(panel, @"Restore failed · Settings kept",
                     @"復元失敗 · 元の設定を維持"));
    }
#endif
    CHECK(gui->hide(p));
    gui->destroy(p);
  }
#ifdef __APPLE__
  // A host without the optional parameter extension polls edits itself,
  // including while the processor is inactive.
  auto basic = host;
  basic.get_extension = [](auto, auto) -> const void * { return nullptr; };
  auto idle = f->create_plugin(f, &basic, id);
  CHECK(idle && idle->init(idle));
  auto controls = static_cast<const clap_plugin_params_t *>(
      idle->get_extension(idle, CLAP_EXT_PARAMS));
  auto presets = static_cast<const clap_plugin_state_t *>(
      idle->get_extension(idle, CLAP_EXT_STATE));
  auto editor = static_cast<const clap_plugin_gui_t *>(
      idle->get_extension(idle, CLAP_EXT_GUI));
  CHECK(controls && presets && editor && bytes.empty());
  CHECK(presets->save(idle, &stream));
  clap_window_t parent{};
  parent.api = CLAP_WINDOW_API_COCOA;
  parent.ptr = m.native();
  checkClapGui(idle, editor, parent);
  NSView *panel = [(NSScrollView *)m.parent.subviews[0] documentView];
  CHECK([panel.subviews[5] accessibilityPerformIncrement]);
  controls->flush(idle, nullptr, &sink);
  CHECK(controls->get_value(idle, 102, &x) && std::abs(x - .1) < 1e-6);
  CHECK(presets->load(idle, &reader) && controls->get_value(idle, 102, &x) &&
        x == 0);
  CHECK([panel.subviews[5].accessibilityValue doubleValue] == 0);
  editor->destroy(idle);
  idle->destroy(idle);
#endif
  out.data32 = &buf.in;
  block.audio_inputs_count = 0;
  buf.x.fill(.25f);
  EXPECT(p->process(p, &block) == CLAP_PROCESS_ERROR && buf.x == Samples{});
  block.audio_inputs_count = 1;
  in.channel_count = 2;
  buf.x.fill(.25f);
  EXPECT(p->process(p, &block) == CLAP_PROCESS_ERROR && buf.x == Samples{});
  in.channel_count = 1;
  p->stop_processing(p);
  buf.x.fill(.25f);
  EXPECT(p->process(p, &block) == CLAP_PROCESS_ERROR && buf.x == Samples{});
  p->deactivate(p);
  CHECK(ports->select(p, 2) && p->activate(p, 48000, 1, frames) &&
        p->start_processing(p));
  buf.x.fill(.25f);
  buf.y.fill(-.5f);
  float *src[] = {buf.in, buf.out};
  float *dst[] = {buf.out, buf.in};
  in.data32 = src;
  out.data32 = dst;
  in.channel_count = out.channel_count = 2;
  EXPECT(measured([&] { return p->process(p, &block); }) ==
         CLAP_PROCESS_CONTINUE);
  EXPECT(std::all_of(buf.x.begin(), buf.x.end(),
                     [](float x) { return x == -.5f; }) &&
         std::all_of(buf.y.begin(), buf.y.end(),
                     [](float x) { return x == .25f; }));
  p->stop_processing(p);
  p->deactivate(p);
  benchmark([&](Timing &b) {
    for (unsigned j = 0; j < settings.size(); ++j) {
      event.param_id = 100 + j;
      event.value = settings[j];
      event.header.time = 0;
      params->flush(p, &events, &sink);
    }
    CHECK(ports->select(p, b.channels) && p->activate(p, b.rate, 1, b.n) &&
          p->start_processing(p));
    clap_audio_buffer_t src{b.input, nullptr, b.channels, 0, 0};
    clap_audio_buffer_t dst{b.output, nullptr, b.channels, 0, 0};
    clap_process_t data{};
    data.frames_count = b.n;
    data.audio_inputs = &src;
    data.audio_outputs = &dst;
    data.audio_inputs_count = data.audio_outputs_count = 1;
    data.out_events = &sink;
    data.steady_time = -1;
    b.measure("clap",
              [&] { return p->process(p, &data) == CLAP_PROCESS_CONTINUE; });
    p->stop_processing(p);
    p->deactivate(p);
  });
  p->destroy(p);
  entry->deinit();
}
// Stack lifetime extends through controller teardown.
class TestHandler final : public IComponentHandler {
public:
  int phase = 0;
  tresult PLUGIN_API beginEdit(ParamID id) override {
    CHECK(id == 102 && phase % 3 == 0);
    ++phase;
    return kResultOk;
  }
  tresult PLUGIN_API performEdit(ParamID id, ParamValue value) override {
    CHECK(id == 102 && phase % 3 == 1 &&
          std::abs(value - (6 + .1 * (1 + phase / 3)) / 12) < 1e-7);
    ++phase;
    return kResultOk;
  }
  tresult PLUGIN_API endEdit(ParamID id) override {
    CHECK(id == 102 && phase % 3 == 2);
    ++phase;
    return kResultOk;
  }
  tresult PLUGIN_API restartComponent(int32) override {
    return kNotImplemented;
  }
  tresult PLUGIN_API queryInterface(const TUID, void **out) override {
    *out = nullptr;
    return kNoInterface;
  }
  uint32 PLUGIN_API addRef() override { return 1; }
  uint32 PLUGIN_API release() override { return 1; }
};

void checkVstVersions(IPluginFactory *factory, const char *expected) {
  FUnknownPtr<IPluginFactory2> details(factory);
  CHECK(details);
  for (int index = 0; index < factory->countClasses(); ++index) {
    PClassInfo2 info{};
    CHECK(details->getClassInfo2(index, &info) == kResultOk);
    if (std::strncmp(info.version, expected, sizeof(info.version)) != 0) {
      std::fprintf(
          stderr,
          "VST3 class %d reports '%.*s', expected '%s' from Cargo.toml\n",
          index, int(sizeof(info.version)), info.version, expected);
      ++failures;
    }
  }
}

// Deliver exchange blocks on the test's main thread, in submission order.
class ExchangeHost final : public HostApplication, public IDataExchangeHandler {
  LFDisplay data{};
  DataExchangeBlock block{&data, sizeof(data), 0};

public:
  IDataExchangeReceiver *receiver = nullptr;
  bool full = false;
  tresult PLUGIN_API queryInterface(const TUID id, void **out) override {
    if (FUnknownPrivate::iidEqual(id, IDataExchangeHandler::iid)) {
      *out = static_cast<IDataExchangeHandler *>(this);
      addRef();
      return kResultTrue;
    }
    return HostApplication::queryInterface(id, out);
  }
  uint32 PLUGIN_API addRef() override { return HostApplication::addRef(); }
  uint32 PLUGIN_API release() override { return HostApplication::release(); }
  tresult PLUGIN_API openQueue(IAudioProcessor *, uint32 size, uint32, uint32,
                               DataExchangeUserContextID c,
                               DataExchangeQueueID *id) override {
    CHECK(receiver && size == sizeof(data));
    TBool background = true;
    receiver->queueOpened(c, size, background);
    CHECK(!background);
    *id = 1;
    return kResultTrue;
  }
  tresult PLUGIN_API closeQueue(DataExchangeQueueID) override {
    receiver->queueClosed(0);
    return kResultTrue;
  }
  tresult PLUGIN_API lockBlock(DataExchangeQueueID,
                               DataExchangeBlock *b) override {
    if (full)
      return kResultFalse;
    *b = block;
    return kResultTrue;
  }
  tresult PLUGIN_API freeBlock(DataExchangeQueueID, DataExchangeBlockID,
                               TBool send) override {
    if (send)
      receiver->onDataExchangeBlocksReceived(0, 1, &block, false);
    return kResultTrue;
  }
  void injectMute() {
    data.flags = 16;
    ++data.sequence;
    receiver->onDataExchangeBlocksReceived(0, 1, &block, false);
  }
};
void checkVstBlocks(IAudioProcessor *processor, ProcessData block,
                    Buffers &buf) {
  auto rejected = [&] {
    buf.y.fill(.5f);
    block.outputs->silenceFlags = 0;
    CHECK(processor->process(block) == kResultFalse && buf.y == Samples{} &&
          block.outputs->silenceFlags == 1);
  };
  block.numInputs = 0;
  rejected();
  block.numInputs = 1;
  block.inputs->numChannels = 2;
  rejected();
  block.inputs->numChannels = 1;
  block.inputs->channelBuffers32 = nullptr;
  rejected();
  block.inputs->channelBuffers32 = &buf.in;

  ParameterChanges invalid;
  int32 index = 0;
  auto q = invalid.addParameterData(103, index);
  CHECK(q && q->addPoint(0, .2, index) == kResultTrue &&
        q->addPoint(8, .3, index) == kResultTrue &&
        q->addPoint(frames, .4, index) == kResultTrue);
  block.inputParameterChanges = &invalid;
  rejected();
  // A rejected batch cannot leak its first two points into the next block.
  buf.x.fill(.25f);
  block.inputParameterChanges = nullptr;
  CHECK(processor->process(block) == kResultOk && !block.outputs->silenceFlags);
  buf.check(1);

  ParameterChanges changes;
  changes.addParameterData(100, index); // No points.
  CHECK(changes.addParameterData(99, index)->addPoint(0, .5, index) ==
        kResultTrue);
  q = changes.addParameterData(103, index);
  CHECK(q && q->addPoint(0, .8, index) == kResultTrue &&
        q->addPoint(1, NAN, index) == kResultTrue &&
        q->addPoint(31, .6, index) == kResultTrue &&
        q->addPoint(frames - 1, .4, index) == kResultTrue);
  block.inputParameterChanges = &changes;
  CHECK(processor->process(block) == kResultTrue);
  CHECK(buf.y.front() == .25f && buf.y.back() < buf.y[31] && buf.y[31] < .25f);
  // A zero-frame flush adopts the last value without consuming samples.
  ParameterChanges flush;
  CHECK(flush.addParameterData(103, index)->addPoint(8, .8, index) ==
        kResultTrue);
  block.inputParameterChanges = &flush;
  block.numSamples = 0;
  auto saved = buf.y;
  CHECK(processor->process(block) == kResultTrue && buf.y == saved);
  block.numSamples = frames;
  block.inputParameterChanges = nullptr;
  for (int i = 0; i < 16; ++i)
    CHECK(processor->process(block) == kResultTrue);
  buf.check(1);
}

void checkVstSize(IPlugView *view) {
  IPlugViewContentScaleSupport *scale = nullptr;
  CHECK(view->queryInterface(IPlugViewContentScaleSupport::iid,
                             (void **)&scale) == kResultTrue);
  CHECK(scale->setContentScaleFactor(0) == kResultFalse);
  scale->release();
  ViewRect invalid(0, 0, 0, 488);
  CHECK(view->onSize(&invalid) == kResultFalse);
  for (int w : {380, 760}) {
    ViewRect size(0, 0, w, 488), actual;
    CHECK(view->onSize(&size) == kResultTrue &&
          view->getSize(&actual) == kResultTrue);
    CHECK(actual.getWidth() == w && actual.getHeight() == 488);
  }
}

void testVst(Module &m) {
#ifdef __APPLE__
  auto bundle =
      [NSBundle bundleWithPath:[NSString stringWithUTF8String:m.path.c_str()]];
  auto ref = CFBundleCreate(nullptr, (__bridge CFURLRef)bundle.bundleURL);
  CHECK(ref &&
        reinterpret_cast<bool (*)(CFBundleRef)>(m.symbol("bundleEntry"))(ref));
#else
  CHECK(reinterpret_cast<bool (*)()>(m.symbol("InitDll"))());
#endif
  auto f = reinterpret_cast<IPluginFactory *(PLUGIN_API *)()>(
      m.symbol("GetPluginFactory"))();
  CHECK(f && f->countClasses() == 2);
  checkVstVersions(f, LF_MANIFEST_VERSION);
  PClassInfo info{};
  CHECK(f->getClassInfo(0, &info) == kResultOk);
  ExchangeHost host;
  auto context = static_cast<IHostApplication *>(&host);
  IComponent *component = nullptr;
  IEditController *ctrl = nullptr;
  IAudioProcessor *processor = nullptr;
  CHECK(f->createInstance(info.cid, IComponent::iid, (void **)&component) ==
            kResultOk &&
        component->initialize(context) == kResultOk);
  CHECK(component->queryInterface(IAudioProcessor::iid, (void **)&processor) ==
        kResultOk);
  TUID cid;
  CHECK(component->getControllerClassId(cid) == kResultOk);
  CHECK(f->createInstance(cid, IEditController::iid, (void **)&ctrl) ==
            kResultOk &&
        ctrl->initialize(context) == kResultOk);
  CHECK(ctrl->getParameterCount() == 5);
  CHECK(ctrl->queryInterface(IDataExchangeReceiver::iid,
                             (void **)&host.receiver) == kResultOk);
  TestHandler handler;
  CHECK(ctrl->setComponentHandler(&handler) == kResultTrue);
  SpeakerArrangement mono = SpeakerArr::kMono, stereo = SpeakerArr::kStereo;
  CHECK(processor->setBusArrangements(&mono, 1, &stereo, 1) == kResultFalse);
  CHECK(component->getState(nullptr) == kResultFalse &&
        component->setState(nullptr) == kResultFalse);
  CHECK(processor->setBusArrangements(&mono, 1, &mono, 1) == kResultOk);
  ProcessSetup setup{kRealtime, kSample32, frames, 48000.};
  for (double rate : unsupported) {
    auto bad = setup;
    bad.sampleRate = rate;
    CHECK(processor->setupProcessing(bad) == kResultFalse);
  }
  CHECK(processor->setupProcessing(setup) == kResultOk);
  CHECK(prepare([&] { return component->setActive(true); }) == kResultOk &&
        processor->setProcessing(true) == kResultOk);
  CHECK(processor->getLatencySamples() == 0);
  Buffers buf;
  AudioBusBuffers in, out;
  in.numChannels = out.numChannels = 1;
  in.channelBuffers32 = &buf.in;
  out.channelBuffers32 = &buf.out;
  ProcessData block;
  block.numSamples = frames;
  block.inputs = &in;
  block.outputs = &out;
  block.numInputs = block.numOutputs = 1;
  CHECK(processor->setupProcessing(setup) == kResultFalse);
  CHECK(processor->getTailSamples() == 1536);
  checkVstBlocks(processor, block, buf);
  ParameterChanges changes;
  int32 index = 0;
  auto q = changes.addParameterData(103, index);
  CHECK(q && q->addPoint(31, 0.6, index) == kResultTrue);
  block.inputParameterChanges = &changes;
  for (int i = 0; i < 24; i++) {
    buf.source(i);
    CHECK(measured([&] { return processor->process(block); }) == kResultOk);
    block.inputParameterChanges = nullptr;
  }
  buf.check(pow(10., -6. / 20));
  MemoryStream s;
  CHECK(component->getState(&s) == kResultTrue && s.getSize() == 68);
  CHECK(s.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk &&
        ctrl->setComponentState(&s) == kResultOk);
  CHECK(std::abs(ctrl->getParamNormalized(103) - 0.6) < 1e-8);
  CHECK(s.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk &&
        component->setState(&s) == kResultOk);
  ParameterChanges tone;
  auto f1 = tone.addParameterData(100, index);
  CHECK(f1 && f1->addPoint(0, 1., index) == kResultTrue);
  block.inputParameterChanges = &tone;
  for (int i = 24; i < 88; i++) {
    buf.source(i);
    CHECK(measured([&] { return processor->process(block); }) == kResultOk);
    block.inputParameterChanges = nullptr;
  }
  buf.checkTone();
  auto view = ctrl->createView(ViewType::kEditor);
  CHECK(view);
  for (int i = 0; i < 2; i++) {
    CHECK(view->attached(m.native(), "other") == kResultFalse);
    CHECK(view->attached(nullptr, m.type) == kResultFalse);
    CHECK(view->attached(m.native(), m.type) == kResultOk);
    CHECK(view->attached(m.native(), m.type) == kResultFalse);
    checkVstSize(view);
    m.verify();
#ifdef __APPLE__
    NSScrollView *scroll = (NSScrollView *)m.parent.subviews[0];
    NSView *panel = scroll.documentView;
    CHECK([panel.subviews[5] accessibilityPerformIncrement]);
    CHECK(handler.phase == 3 * (i + 1));
    if (i == 0) {
      host.injectMute();
      CHECK(statusIs(panel, @"Muted · Restart processing in host",
                     @"消音中 · ホストで処理を再開"));
      CHECK(processor->setProcessing(false) == kResultTrue &&
            processor->setProcessing(true) == kResultTrue);
      host.full = true;
      CHECK(processor->process(block) == kResultTrue);
      host.full = false;
      CHECK(processor->process(block) == kResultTrue);
      EXPECT(!statusIs(panel, @"Muted · Restart processing in host",
                       @"消音中 · ホストで処理を再開"));
      host.injectMute();
      CHECK(statusIs(panel, @"Muted · Restart processing in host",
                     @"消音中 · ホストで処理を再開"));
      CHECK(processor->setProcessing(false) == kResultTrue &&
            processor->setProcessing(true) == kResultTrue);
      CHECK(processor->process(block) == kResultTrue);
      CHECK(processor->setProcessing(false) == kResultTrue &&
            component->setActive(false) == kResultTrue);
      EXPECT(statusIs(panel, @"Standby", @"待機中"));
    } else {
      EXPECT(statusIs(panel, @"Standby", @"待機中"));
      MemoryStream empty;
      double previous = ctrl->getParamNormalized(102);
      CHECK(ctrl->setComponentState(&empty) == kResultFalse);
      CHECK(statusIs(panel, @"Restore failed · Settings kept",
                     @"復元失敗 · 元の設定を維持"));
      CHECK(ctrl->getParamNormalized(102) == previous);
      CHECK(s.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk &&
            ctrl->setComponentState(&s) == kResultOk);
      [panel.timer fire];
      CHECK([panel.subviews[5].accessibilityValue doubleValue] == 0);
    }
#endif
    CHECK(view->removed() == kResultOk);
  }
  view->release();
  processor->setProcessing(false);
  component->setActive(false);
  auto bad = setup;
  bad.sampleRate = 192000.;
  CHECK(processor->setupProcessing(bad) == kResultFalse);
  CHECK(component->setActive(true) == kResultOk);
  EXPECT(processor->setProcessing(true) == kResultFalse);
  EXPECT(processor->getTailSamples() == 0);
  buf.x.fill(.125f);
  out.channelBuffers32 = &buf.in;
  EXPECT(processor->process(block) == kResultFalse && buf.x == Samples{} &&
         out.silenceFlags == 1);
  component->setActive(false);
  CHECK(processor->setupProcessing(setup) == kResultTrue &&
        component->setActive(true) == kResultTrue);
  CHECK(processor->setProcessing(true) == kResultTrue);
  buf.source(0);
  out.channelBuffers32 = &buf.out;
  CHECK(processor->process(block) == kResultTrue);
  CHECK(processor->setProcessing(false) == kResultTrue);
  component->setActive(false);
  benchmark([&](Timing &b) {
    SpeakerArrangement layout =
        b.channels == 1 ? SpeakerArr::kMono : SpeakerArr::kStereo;
    ProcessSetup config{kRealtime, kSample32, int32(b.n), double(b.rate)};
    CHECK(processor->setBusArrangements(&layout, 1, &layout, 1) == kResultOk);
    CHECK(processor->setupProcessing(config) == kResultOk &&
          component->setActive(true) == kResultOk &&
          processor->setProcessing(true) == kResultOk);
    AudioBusBuffers src, dst;
    src.numChannels = dst.numChannels = int32(b.channels);
    src.channelBuffers32 = b.input;
    dst.channelBuffers32 = b.output;
    ProcessData data;
    data.numSamples = int32(b.n);
    data.inputs = &src;
    data.outputs = &dst;
    data.numInputs = data.numOutputs = 1;
    ParameterChanges initial;
    for (unsigned j = 0; j < settings.size(); ++j) {
      auto id = 100 + j;
      int32 at = 0;
      auto queue = initial.addParameterData(id, at);
      CHECK(queue &&
            queue->addPoint(0, ctrl->plainParamToNormalized(id, settings[j]),
                            at) == kResultOk);
    }
    data.inputParameterChanges = &initial;
    b.measure("vst3", [&] {
      auto status = processor->process(data);
      data.inputParameterChanges = nullptr;
      return status == kResultOk;
    });
    CHECK(processor->setProcessing(false) == kResultOk &&
          component->setActive(false) == kResultOk);
  });
  host.receiver->release();
  ctrl->terminate();
  ctrl->release();
  processor->release();
  component->terminate();
  component->release();
  f->release();
#ifdef __APPLE__
  CHECK(reinterpret_cast<bool (*)()>(m.symbol("bundleExit"))());
  CFRelease(ref);
#else
  CHECK(reinterpret_cast<bool (*)()>(m.symbol("ExitDll"))());
#endif
}
#ifdef __APPLE__
void checkEditor(AudioUnit au, NSView *panel) {
  NSView *bypass = panel.subviews[0], *slider = panel.subviews[1],
         *reset = panel.subviews[2], *meter = panel.subviews[9];
  for (NSView *item in panel.subviews) {
    CHECK(item.isAccessibilityElement && item.accessibilityLabel.length);
    bool interactive = [panel.subviews indexOfObject:item] < 9;
    CHECK(item.acceptsFirstResponder == interactive &&
          item.canBecomeKeyView == interactive);
  }
  CHECK([slider.accessibilityRole isEqualToString:NSAccessibilitySliderRole]);
  CHECK([reset.accessibilityRole isEqualToString:NSAccessibilityButtonRole]);
  CHECK([bypass.accessibilityRole isEqualToString:NSAccessibilityCheckBoxRole]);
  CHECK(
      [meter.accessibilityRole isEqualToString:NSAccessibilityStaticTextRole]);
  CHECK([meter.accessibilityValue isEqual:meter.accessibilityValueDescription]);
  CHECK([slider.accessibilityMinValue doubleValue] == -3 &&
        [slider.accessibilityMaxValue doubleValue] == 3);
  CHECK(![slider accessibilityPerformPress] &&
        ![reset accessibilityPerformIncrement] &&
        ![meter accessibilityPerformPress]);
  auto verify = [&](double value) {
    float actual;
    CHECK(!AudioUnitGetParameter(au, 100, 0, 0, &actual));
    CHECK(std::abs(actual - value) < 1e-6 &&
          std::abs([slider.accessibilityValue doubleValue] - value) < 1e-6);
  };
  CHECK([slider becomeFirstResponder]);
  [slider setAccessibilityValue:@2.5];
  [slider setAccessibilityValue:[NSNull null]];
  verify(2.5);
  CHECK([slider accessibilityPerformDecrement]);
  verify(2.4);
  CHECK([reset accessibilityPerformPress]);
  verify(0);
  for (NSNumber *value in @[ @YES, @YES, @NO ]) {
    [bypass setAccessibilityValue:value];
    float actual;
    CHECK(!AudioUnitGetParameter(au, 104, 0, 0, &actual) &&
          actual == value.floatValue);
    CHECK([bypass.accessibilityValue isEqual:value]);
  }

  // Direct method calls on an unattached view. No window or system input.
  CHECK(!panel.window);
  HostInput *input = [HostInput new];
  NSEvent *event = (NSEvent *)(id)input;
  auto key = [&](NSView *item, unsigned short code, bool fine = false) {
    input.keyCode = code;
    input.modifierFlags = fine ? NSEventModifierFlagShift : 0;
    [item keyDown:event];
    [item keyUp:event];
  };
  key(slider, 126);
  verify(.1);
  key(slider, 125, true);
  verify(.09);
  key(slider, 116);
  verify(1.09);
  key(slider, 121);
  verify(.09);
  key(slider, 115);
  verify(-3);
  key(slider, 119);
  verify(3);
  key(reset, 49);
  verify(0);

  auto point = [&](double x) {
    input.locationInWindow =
        [panel convertPoint:NSMakePoint(x, 120) toView:nil];
  };
  point(456);
  [slider mouseDown:event];
  point(524);
  [slider mouseDragged:event];
  verify(1);
  input.keyCode = 53;
  [slider keyDown:event];
  [slider mouseUp:event];
  verify(0);

  point(320);
  [slider mouseDown:event];
  verify(-2);
  [panel lost:nil];
  point(524);
  [slider mouseDragged:event];
  [slider mouseUp:event];
  verify(-2);
  CHECK([slider resignFirstResponder]);

  // Releasing outside a reset button must not activate it.
  auto center = [reset convertPoint:NSMakePoint(20, 20) toView:nil];
  input.locationInWindow = center;
  [reset mouseDown:event];
  point(456);
  [reset mouseUp:event];
  verify(-2);
  input.locationInWindow = center;
  [reset mouseDown:event];
  [reset mouseUp:event];
  verify(0);
}

void checkAuRecall(AudioUnit au, NSView *panel) {
  CFPropertyListRef data = nullptr;
  UInt32 size = sizeof(data);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &data,
                              &size));
  NSDictionary *preset = CFBridgingRelease(data);
  auto restore = [&](NSDictionary *dict) {
    CFPropertyListRef state = (__bridge CFPropertyListRef)dict;
    return AudioUnitSetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &state,
                                sizeof(state));
  };
  NSView *slider = panel.subviews[1];
  [slider setAccessibilityValue:@2];
  NSMutableDictionary *bad = [preset mutableCopy];
  bad[@"manufacturer"] = @0;
  CHECK(restore(bad) == kAudioUnitErr_InvalidPropertyValue);
  bad = [preset mutableCopy];
  bad[@"data"] = [preset[@"data"] subdataWithRange:NSMakeRange(0, 67)];
  CHECK(restore(bad) == kAudioUnitErr_InvalidPropertyValue);
  CHECK(statusIs(panel, @"Restore failed · Settings kept",
                 @"復元失敗 · 元の設定を維持"));
  float actual;
  CHECK(!AudioUnitGetParameter(au, 100, 0, 0, &actual) && actual == 2);
  CHECK([slider.accessibilityValue doubleValue] == 2);
  [slider emit:1 event:nil value:592];
  CHECK(restore(preset) == noErr);
  [panel.timer fire];
  [slider emit:2 event:nil value:660];
  [slider emit:4 event:nil value:660];
  CHECK(!AudioUnitGetParameter(au, 100, 0, 0, &actual) && actual == 0);
  CHECK([slider.accessibilityValue doubleValue] == 0);
}

void checkAuParameters(AudioUnit au) {
  Float64 tail = 0;
  UInt32 size = sizeof(tail);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_TailTime, 0, 0, &tail,
                              &size) &&
        std::abs(tail - .032) < 1e-9);
  AudioUnitParameterInfo info{};
  size = sizeof(info);
  CHECK(AudioUnitGetProperty(au, kAudioUnitProperty_ParameterInfo, 0, 99, &info,
                             &size) == kAudioUnitErr_InvalidParameter);
  float actual;
  CHECK(AudioUnitGetParameter(au, 99, 0, 0, &actual) ==
        kAudioUnitErr_InvalidParameter);
  CHECK(AudioUnitSetParameter(au, 99, 0, 0, 1, 0) ==
        kAudioUnitErr_InvalidParameter);
  CHECK(AudioUnitSetParameter(au, 103, 0, 0, NAN, 0) ==
        kAudioUnitErr_InvalidParameterValue);
  CHECK(!AudioUnitGetParameter(au, 103, 0, 0, &actual) && actual == -6);
  AudioUnitParameterEvent invalid{};
  invalid.eventType = kParameterEvent_Ramped;
  invalid.parameter = 104;
  invalid.eventValues.ramp = {0, 8, 0, 1};
  CHECK(AudioUnitScheduleParameters(au, &invalid, 1) == kAudio_ParamError);
  invalid.parameter = 103;
  invalid.eventType = kParameterEvent_Immediate;
  invalid.eventValues.immediate = {UINT32_MAX, 1};
  CHECK(AudioUnitScheduleParameters(au, &invalid, 1) == kAudio_ParamError);

  AudioUnitParameterEvent ignored[3]{};
  ignored[0].parameter = 99;
  ignored[1].parameter = 103;
  ignored[1].eventType = kParameterEvent_Immediate;
  ignored[1].eventValues.immediate = {0, NAN};
  ignored[2].parameter = 103;
  ignored[2].eventType = kParameterEvent_Ramped;
  ignored[2].eventValues.ramp = {0, 8, NAN, 1};
  CHECK(!AudioUnitScheduleParameters(au, ignored, 1));
  for (unsigned j : {1u, 2u})
    CHECK(AudioUnitScheduleParameters(au, &ignored[j], 1) ==
          kAudioUnitErr_InvalidParameterValue);
}

void testAU(Module &m) {
  AudioComponentDescription desc{'aufx', 'LvFm', 'Smnl', 0, 0};
  auto factory = reinterpret_cast<AudioComponentFactoryFunction>(
      m.symbol("LiveFormantFactory"));
  auto component = AudioComponentRegister(&desc, CFSTR("semnil: Live Formant"),
                                          256, factory);
  CHECK(component);
  AudioUnit au = nullptr;
  CHECK(!AudioComponentInstanceNew(component, &au));
  auto saveState = [au]() -> NSDictionary * {
    CFPropertyListRef data = nullptr;
    UInt32 size = sizeof(data);
    CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &data,
                                &size));
    return CFBridgingRelease(data);
  };
  NSString *initialName = saveState()[@"name"];
  CHECK([initialName isEqualToString:@"Untitled"]);
  AudioStreamBasicDescription fmt{32000.,
                                  kAudioFormatLinearPCM,
                                  UInt32(kAudioFormatFlagsNativeFloatPacked) |
                                      kAudioFormatFlagIsNonInterleaved,
                                  4,
                                  1,
                                  4,
                                  1,
                                  32,
                                  0};
  auto set = [&](unsigned scope) {
    return AudioUnitSetProperty(au, kAudioUnitProperty_StreamFormat, scope, 0,
                                &fmt, sizeof(fmt));
  };
  for (double rate : unsupported) {
    fmt.mSampleRate = rate;
    CHECK(set(1) == kAudioUnitErr_FormatNotSupported);
    CHECK(set(2) == kAudioUnitErr_FormatNotSupported);
  }
  fmt.mSampleRate = 48000;
  fmt.mFormatFlags &= ~kAudioFormatFlagIsNonInterleaved;
  EXPECT(!set(1) && !set(2));
  fmt.mFormatFlags |= kAudioFormatFlagIsNonInterleaved;
  CHECK(!set(1) && !set(2));
  struct Pull : Buffers {
    AudioUnit requestReset = nullptr;
    bool silent = false;
  } buf;
  AURenderCallbackStruct cb{
      [](void *c, AudioUnitRenderActionFlags *flags, const AudioTimeStamp *,
         UInt32, UInt32 frames, AudioBufferList *b) -> OSStatus {
        auto &buf = *static_cast<Pull *>(c);
        if (buf.silent)
          *flags |= kAudioUnitRenderAction_OutputIsSilence;
        if (buf.requestReset) {
          auto unit = buf.requestReset;
          buf.requestReset = nullptr;
          // The mock input holds this one render open while a second
          // thread requests reset through the public AU selector.
          auto reset = std::async(std::launch::async, [unit] {
            return AudioUnitReset(unit, 0, 0);
          });
          CHECK(reset.wait_for(std::chrono::seconds(2)) ==
                std::future_status::ready);
          CHECK(reset.get() == noErr);
        }
        if (!b->mBuffers[0].mData)
          b->mBuffers[0].mData = buf.in;
        else
          std::memcpy(b->mBuffers[0].mData, buf.in, frames * sizeof(float));
        return noErr;
      },
      &buf};
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_SetRenderCallback, 1, 0,
                              &cb, sizeof(cb)));
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, -6., 0) &&
        !prepare([&] { return AudioUnitInitialize(au); }));
  checkAuParameters(au);
  Float64 latency = 1;
  UInt32 size = sizeof(latency);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_Latency, 0, 0, &latency,
                              &size) &&
        latency == 0);
  for (UInt32 id = 100; id <= 104; ++id) {
    AudioUnitParameterInfo info{};
    size = sizeof(info);
    CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_ParameterInfo, 0, id,
                                &info, &size));
    CHECK((info.flags & kAudioUnitParameterFlag_HasCFNameString) &&
          info.cfNameString && CFStringGetLength(info.cfNameString));
    CHECK([(__bridge NSString *)info.cfNameString
        isEqualToString:[NSString stringWithUTF8String:info.name]]);
    if (info.flags & kAudioUnitParameterFlag_CFNameRelease)
      CFRelease(info.cfNameString);
  }
  AUPreset custom{-1, CFSTR("Voice A")};
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_PresentPreset, 0, 0,
                              &custom, sizeof(custom)));
  NSDictionary *dict = saveState();
  CHECK([dict[@"name"] isEqualToString:@"Voice A"]);
  CHECK([dict[@"type"] unsignedIntValue] == 'aufx' &&
        [dict[@"data"] length] == 68);

  struct PresetChanges {
    unsigned count = 0;
    NSString *name = nil;

    static NSString *currentName(AudioUnit unit) {
      AUPreset preset{};
      UInt32 size = sizeof(preset);
      CHECK(!AudioUnitGetProperty(unit, kAudioUnitProperty_PresentPreset, 0, 0,
                                  &preset, &size));
      return CFBridgingRelease(preset.presetName);
    }
  } changes;
  auto listener = [](void *context, AudioUnit unit, AudioUnitPropertyID id,
                     AudioUnitScope scope, AudioUnitElement element) {
    CHECK(id == kAudioUnitProperty_PresentPreset &&
          scope == kAudioUnitScope_Global && element == 0);
    auto &observed = *static_cast<PresetChanges *>(context);
    observed.name = PresetChanges::currentName(unit);
    ++observed.count;
  };
  CHECK(!AudioUnitAddPropertyListener(au, kAudioUnitProperty_PresentPreset,
                                      listener, &changes));
  custom.presetName = CFSTR("Voice B");
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_PresentPreset, 0, 0,
                              &custom, sizeof(custom)));
  CHECK(changes.count == 1 && [changes.name isEqualToString:@"Voice B"]);
  changes.count = 0;

  AudioTimeStamp time{};
  time.mFlags = kAudioTimeStampSampleTimeValid;
  auto render = [&](int i) {
    buf.source(i);
    AudioUnitRenderActionFlags flags = 0;
    time.mSampleTime = i * frames;
    AudioBufferList b{1, {{1, frames * 4, buf.out}}};
    auto call = [&] {
      return AudioUnitRender(au, &flags, &time, 0, frames, &b);
    };
    // The concurrency fixture allocates its own worker and waits in the mock.
    CHECK(!(buf.requestReset ? call() : measured(call)));
    CHECK(b.mBuffers[0].mData == buf.out);
    if (buf.silent)
      CHECK((flags & kAudioUnitRenderAction_OutputIsSilence) &&
            buf.y == Samples{});
  };

  auto restoreState = [au](NSDictionary *state) {
    CFPropertyListRef data = (__bridge CFPropertyListRef)state;
    return AudioUnitSetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &data,
                                sizeof(data));
  };
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, 0., 0));
  // Consume the 0 dB edit and let the 240-frame gain ramp finish before
  // attempting to restore the saved -6 dB setting.
  for (int i = 0; i < 5; ++i)
    render(i);
  CHECK(buf.y == buf.x);
  NSMutableDictionary *modified = [dict mutableCopy];
  modified[@"name"] = @42;
  CHECK(restoreState(modified) == kAudioUnitErr_InvalidPropertyValue);
  CHECK(changes.count == 0);
  CHECK([PresetChanges::currentName(au) isEqualToString:@"Voice B"]);
  AudioUnitParameterValue level = -1;
  CHECK(!AudioUnitGetParameter(au, 103, 0, 0, &level) && level == 0);
  for (int i = 5; i < 10; ++i) {
    render(i);
    CHECK(buf.y == buf.x);
  }

  CHECK(!restoreState(dict));
  EXPECT(changes.count == 1 && [changes.name isEqualToString:@"Voice A"]);
  CHECK([PresetChanges::currentName(au) isEqualToString:@"Voice A"]);
  CHECK(!AudioUnitGetParameter(au, 103, 0, 0, &level) && level == -6);
  for (int i = 10; i < 16; ++i)
    render(i);
  buf.check(pow(10., -6. / 20));

  changes.count = 0;
  [modified removeObjectForKey:@"name"];
  CHECK(!restoreState(modified));
  EXPECT(changes.count == 1 && [changes.name isEqualToString:initialName]);
  EXPECT([PresetChanges::currentName(au) isEqualToString:initialName]);
  EXPECT([saveState()[@"name"] isEqualToString:initialName]);
  CHECK(!AudioUnitRemovePropertyListenerWithUserData(
      au, kAudioUnitProperty_PresentPreset, listener, &changes));
  AudioUnitParameterEvent ev{};
  ev.parameter = 103;
  ev.eventType = kParameterEvent_Ramped;
  ev.eventValues.ramp = {0, 256, -6.f, 0.f};
  CHECK(!AudioUnitScheduleParameters(au, &ev, 1));
  for (int i = 16; i < 28; i++)
    render(i);
  buf.check(1.);
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, -6, 0));
  UInt32 direct = 1;
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_BypassEffect, 0, 0,
                              &direct, sizeof(direct)));
  UInt32 bypass = 0;
  size = sizeof(bypass);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_BypassEffect, 0, 0,
                              &bypass, &size) &&
        bypass == 1);
  for (int i = 28; i < 36; i++)
    render(i);
  buf.check(1.);
  direct = 0;
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_BypassEffect, 0, 0,
                              &direct, sizeof(direct)));
  CHECK(!AudioUnitSetParameter(au, 100, 0, 0, 3, 0));
  for (int i = 36; i < 100; i++)
    render(i);
  buf.checkTone();
  AudioUnitParameterEvent batch[2] = {ev, ev};
  batch[0].eventValues.ramp = {0, 1, -6.f, -18.f};
  batch[1].eventValues.ramp.durationInFrames = 0;
  CHECK(AudioUnitScheduleParameters(au, batch, 2) != noErr);
  render(100);
  float gain = 0;
  EXPECT(!AudioUnitGetParameter(au, 103, 0, 0, &gain) && gain == -6.f);
  CHECK(!AudioUnitScheduleParameters(au, batch, 1));
  CHECK(!AudioUnitReset(au, 0, 0));
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, -3, 8));
  render(101);
  EXPECT(!AudioUnitGetParameter(au, 103, 0, 0, &gain) && gain == -3.f);
  // A reset arriving while the input is being pulled applies to the next
  // block. It cannot erase the in-flight block's parameter timeline.
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, -9, 7));
  buf.requestReset = au;
  render(102);
  EXPECT(!buf.requestReset && !AudioUnitGetParameter(au, 103, 0, 0, &gain) &&
         gain == -9.f);
  // The same timestamp must pull fresh input after the deferred reset.
  buf.y.fill(0.f);
  render(102);
  EXPECT(buf.y != Samples{});
  AudioUnitCocoaViewInfo info{};
  size = sizeof(info);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_CocoaUI, 0, 0, &info,
                              &size));
  auto cls = NSClassFromString((__bridge NSString *)info.mCocoaAUViewClass[0]);
  CHECK(cls);
  CFRelease(info.mCocoaAUViewClass[0]);
  CFRelease(info.mCocoaAUViewBundleLocation);
  for (int i = 0; i < 2; i++)
    @autoreleasepool {
      id<AUCocoaUIBase> provider = [[cls alloc] init];
      NSView *view = [provider uiViewForAudioUnit:au withSize:NSZeroSize];
      CHECK(view);
      m.verify(view);
      NSScrollView *scroll = (NSScrollView *)view.subviews[0];
      NSView *panel = scroll.documentView;
      CHECK([panel.subviews[5] accessibilityPerformIncrement]);
      float actual = 0;
      CHECK(!AudioUnitGetParameter(au, 102, 0, 0, &actual));
      CHECK(std::abs(actual - .1 * (i + 1)) < 1e-6);
      direct = 1 - i;
      CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_BypassEffect, 0, 0,
                                  &direct, sizeof(direct)));
      // AU parameter listeners deliver asynchronously on the main run loop.
      auto deadline =
          std::chrono::steady_clock::now() + std::chrono::seconds(1);
      while ([[panel.subviews[0] accessibilityValue] unsignedIntValue] !=
                 direct &&
             std::chrono::steady_clock::now() < deadline)
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, .01, true);
      EXPECT([[panel.subviews[0] accessibilityValue] unsignedIntValue] ==
             direct);
      // Send model actions directly, without synthesizing user input.
      [panel.subviews[1] emit:1 event:nil value:456];
      CHECK(!AudioUnitReset(au, 0, 0));
      render(103 + i);
      CHECK(panel.timer.valid);
      [panel.timer fire];
      [panel.subviews[1] emit:2 event:nil value:524];
      [panel.subviews[1] emit:4 event:nil value:524];
      EXPECT(!AudioUnitGetParameter(au, 100, 0, 0, &actual) && actual == 1.f);
      if (i == 1) {
        CHECK([provider interfaceVersion] == 0 &&
              [[(NSObject *)provider description]
                  isEqualToString:@"Live Formant"]);
        checkEditor(au, panel);
        checkAuRecall(au, panel);
      }
    }
  buf.silent = true;
  CHECK(!AudioUnitReset(au, 0, 0));
  buf.y.fill(.5f);
  render(105);
  CHECK(!AudioUnitUninitialize(au));
  CHECK(AudioUnitScheduleParameters(au, &ev, 1) == kAudioUnitErr_Uninitialized);
  fmt.mSampleRate = 32000;
  CHECK(set(2) == kAudioUnitErr_FormatNotSupported);
  @autoreleasepool {
    id<AUCocoaUIBase> provider = [[cls alloc] init];
    NSView *view = [provider uiViewForAudioUnit:au withSize:NSZeroSize];
    NSScrollView *scroll = (NSScrollView *)view.subviews[0];
    EXPECT(statusIs(scroll.documentView, @"Unsupported sample rate",
                    @"未対応のサンプルレート"));
  }
  CHECK(!AudioComponentInstanceDispose(au));
  benchmark([&](Timing &b) {
    AudioUnit unit = nullptr;
    CHECK(!AudioComponentInstanceNew(component, &unit));
    fmt.mSampleRate = b.rate;
    fmt.mChannelsPerFrame = b.channels;
    for (auto scope : {kAudioUnitScope_Input, kAudioUnitScope_Output})
      CHECK(!AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, scope,
                                  0, &fmt, sizeof(fmt)));
    AURenderCallbackStruct pull{
        [](void *context, AudioUnitRenderActionFlags *, const AudioTimeStamp *,
           UInt32, UInt32 count, AudioBufferList *buffers) -> OSStatus {
          auto &t = *static_cast<Timing *>(context);
          if (count != t.n || buffers->mNumberBuffers != t.channels)
            return kAudio_ParamError;
          for (unsigned j = 0; j < t.channels; ++j) {
            auto &channel = buffers->mBuffers[j];
            if (!channel.mData)
              channel.mData = t.input[j];
            else if (channel.mDataByteSize < count * sizeof(float))
              return kAudio_ParamError;
            else
              std::memcpy(channel.mData, t.input[j], count * sizeof(float));
          }
          return noErr;
        },
        &b};
    CHECK(!AudioUnitSetProperty(unit, kAudioUnitProperty_SetRenderCallback,
                                kAudioUnitScope_Input, 0, &pull, sizeof(pull)));
    for (unsigned j = 0; j < settings.size(); ++j)
      CHECK(!AudioUnitSetParameter(unit, 100 + j, 0, 0, float(settings[j]), 0));
    CHECK(!AudioUnitInitialize(unit));
    AudioTimeStamp stamp{};
    stamp.mFlags = kAudioTimeStampSampleTimeValid;
    struct {
      AudioBufferList list;
      AudioBuffer second;
    } dest{{b.channels, {{1, b.n * 4, b.output[0]}}},
           {1, b.n * 4, b.output[1]}};
    b.measure("au", [&] {
      AudioUnitRenderActionFlags flags = 0;
      auto result = AudioUnitRender(unit, &flags, &stamp, 0, b.n, &dest.list);
      stamp.mSampleTime += b.n;
      return result == noErr;
    });
    CHECK(!AudioUnitUninitialize(unit) && !AudioComponentInstanceDispose(unit));
  });
}
#endif
} // namespace
int main(int argc, char **argv) {
  CHECK(argc >= 3);
#ifdef __APPLE__
  @autoreleasepool {
    [NSApplication sharedApplication];
#endif
    probeControl();
    std::fputs("Probe controls passed, loading effect\n", stderr);
    Module m(argv[2]);
    std::fputs("Loaded effect, starting format checks\n", stderr);
    std::string format = argv[1];
    if (format == "clap")
      testClap(m);
    else if (format == "vst3") {
      // Packaging passes the current Cargo.toml version to catch stale builds.
      if (argc > 3)
        CHECK(std::strcmp(argv[3], LF_MANIFEST_VERSION) == 0);
      testVst(m);
    }
#ifdef __APPLE__
    else if (format == "component")
      testAU(m);
#endif
    else
      return 2;
    if (failures)
      return 1;
    std::printf(
        "%s: audio, state, delay report, editor detach/reattach passed\n",
        argv[1]);
#ifdef __APPLE__
  }
#endif
  return 0;
}
