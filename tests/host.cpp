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
@interface NSView (HostTest)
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

void testClap(Module &m) {
  auto entry = static_cast<const clap_plugin_entry_t *>(m.symbol("clap_entry"));
  CHECK(entry->init(m.path.c_str()));
  auto f = static_cast<const clap_plugin_factory_t *>(
      entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
  CHECK(f && f->get_plugin_count(f) == 1);
  clap_host_t host{CLAP_VERSION,
                   nullptr,
                   "Test",
                   "semnil",
                   "",
                   "1",
                   [](auto, auto) -> const void * { return nullptr; },
                   [](auto) {},
                   [](auto) {},
                   [](auto) {}};
  auto p = f->create_plugin(f, &host, f->get_plugin_descriptor(f, 0)->id);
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
  for (double rate : unsupported)
    CHECK(!p->activate(p, rate, 1, frames));
  CHECK(prepare([&] { return p->activate(p, 48000, 1, frames); }) &&
        latency->get(p) == 0);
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
  CHECK(state->load(p, &reader));
  CHECK(p->start_processing(p));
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
  for (int i = 0; i < 2; ++i) {
    clap_window_t w{};
    w.ptr = m.native();
#ifdef __APPLE__
    w.api = CLAP_WINDOW_API_COCOA;
#else
    w.api = CLAP_WINDOW_API_WIN32;
#endif
    CHECK(gui->create(p, w.api, false) && gui->set_parent(p, &w) &&
          gui->show(p));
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
    }
#endif
    CHECK(gui->hide(p));
    gui->destroy(p);
  }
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
  SpeakerArrangement mono = SpeakerArr::kMono;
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
    CHECK(view->attached(m.native(), m.type) == kResultOk);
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
void testAU(Module &m) {
  AudioComponentDescription desc{'aufx', 'LvFm', 'Smnl', 0, 0};
  auto factory = reinterpret_cast<AudioComponentFactoryFunction>(
      m.symbol("LiveFormantFactory"));
  auto component = AudioComponentRegister(&desc, CFSTR("semnil: Live Formant"),
                                          256, factory);
  CHECK(component);
  AudioUnit au = nullptr;
  CHECK(!AudioComponentInstanceNew(component, &au));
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
  } buf;
  AURenderCallbackStruct cb{
      [](void *c, AudioUnitRenderActionFlags *, const AudioTimeStamp *, UInt32,
         UInt32 frames, AudioBufferList *b) -> OSStatus {
        auto &buf = *static_cast<Pull *>(c);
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
  Float64 latency = 1;
  UInt32 size = sizeof(latency);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_Latency, 0, 0, &latency,
                              &size) &&
        latency == 0);
  CFPropertyListRef data = nullptr;
  size = sizeof(data);
  CHECK(!AudioUnitGetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &data,
                              &size));
  NSDictionary *dict = (__bridge NSDictionary *)data;
  CHECK([dict[@"type"] unsignedIntValue] == 'aufx' &&
        [dict[@"data"] length] == 68);
  CHECK(!AudioUnitSetParameter(au, 103, 0, 0, 0., 0));
  CHECK(!AudioUnitSetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, &data,
                              size));
  CFRelease(data);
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
  };
  for (int i = 0; i < 16; i++)
    render(i);
  buf.check(pow(10., -6. / 20));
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
    }
  CHECK(!AudioUnitUninitialize(au));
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
    else if (format == "vst3")
      testVst(m);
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
