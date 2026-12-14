#include "common.hpp"
#import <AppKit/AppKit.h>
#import <AudioToolbox/AUCocoaUIView.h>
#import <AudioToolbox/AudioToolbox.h>
#include <AudioUnitSDK/AUEffectBase.h>
#include <AudioUnitSDK/AUPlugInDispatch.h>
#include <atomic>
#include <bit>
using namespace ausdk;
namespace {
constexpr AudioUnitPropertyID displayProperty = 0x4c464450;
struct Telemetry {
  LFDisplay data;
  UInt32 state;
  UInt32 generation, reset, rejected;
};
NSString *const defaultPresetName = @"Untitled";
constexpr auto bypass = kAudioUnitProperty_BypassEffect;
constexpr auto cocoa = kAudioUnitProperty_CocoaUI;
constexpr auto invalid = kAudioUnitErr_InvalidParameter;
constexpr auto formatError = kAudioUnitErr_FormatNotSupported;
double clampValue(unsigned id, double x) {
  auto p = lf::param(lf::ordinal(id));
  return p.unit ? std::clamp(x, p.minimum, p.maximum) : double(x >= 0.5);
}
} // namespace
@interface LFAudioUnitFactory : NSObject <AUCocoaUIBase>
@end
class LiveFormant final : public AUEffectBase {
  lf::Core core;
  // An immediate edit changes the upper half. Render publishes ramp progress
  // only if that exact request has not been replaced by the control thread.
  std::array<std::atomic<uint64_t>, 5> current{};
  std::array<uint64_t, 5> consumed{};
  std::atomic<UInt32> state{1}, generation{0}, resets{0}, rejected{0};
  // Reset publishes only an epoch. The audio owner resets both the SDK
  // timestamp and Rust engine at the start of the next render.
  std::atomic<UInt32> requestedReset{0}, nextEdit{0};
  UInt32 renderedReset = 0, eventReset = 0;
  std::atomic_flag busy = ATOMIC_FLAG_INIT;
  struct Access {
    std::atomic_flag &flag;
    bool acquired;
    explicit Access(std::atomic_flag &f)
        : flag(f), acquired(!f.test_and_set()) {}
    ~Access() {
      if (acquired)
        flag.clear();
    }
  };
  void syncEvents(UInt32 epoch) {
    if (eventReset != epoch) {
      core.events.clear();
      eventReset = epoch;
    }
  }
  static_assert(std::atomic<uint64_t>::is_always_lock_free);
  static float value(uint64_t word) {
    return std::bit_cast<float>(uint32_t(word));
  }
  void request(int j, float x) {
    uint64_t serial = ++nextEdit;
    current[j].store((serial << 32) | std::bit_cast<uint32_t>(x));
  }
  lf::Values settings() {
    lf::Values v;
    for (int i = 0; i < 5; i++)
      v[i] = value(current[i].load());
    return v;
  }

public:
  explicit LiveFormant(AudioUnit au) : AUEffectBase(au) {
    CreateElements();
    for (int i = 0; i < 5; i++)
      Globals()->SetParameter(100 + i, float(lf::param(i).initial));
  }
  UInt32 SupportedNumChannels(const AUChannelInfo **out) override {
    static const AUChannelInfo options[] = {{1, 1}, {2, 2}};
    if (out)
      *out = options;
    return 2;
  }
  bool ValidFormat(AudioUnitScope s, AudioUnitElement e,
                   const AudioStreamBasicDescription &fmt) override {
    if (!lf::rateOK(fmt.mSampleRate)) {
      if (!IsInitialized())
        state = 2;
      return false;
    }
    // AUBase permits the equivalent interleaving flags for a single plane.
    return fmt.mChannelsPerFrame >= 1 && fmt.mChannelsPerFrame <= 2 &&
           AUEffectBase::ValidFormat(s, e, fmt);
  }
  OSStatus Initialize() override {
    auto in = GetInput0().GetStreamFormat(),
         out = GetOutput0().GetStreamFormat();
    if (!lf::rateOK(in.mSampleRate) || !lf::rateOK(out.mSampleRate)) {
      state = 2;
      return formatError;
    }
    if (in.mSampleRate != out.mSampleRate ||
        in.mChannelsPerFrame != out.mChannelsPerFrame)
      return formatError;
    auto r = AUEffectBase::Initialize();
    if (r)
      return r;
    core.saved = settings();
    if (!core.prepare(in.mSampleRate, GetMaxFramesPerSlice(),
                      in.mChannelsPerFrame)) {
      AUEffectBase::Cleanup();
      return kAudioUnitErr_FailedInitialization;
    }
    for (int j = 0; j < 5; j++)
      consumed[j] = current[j].load();
    renderedReset = eventReset = requestedReset.load();
    state = 3;
    ++resets;
    return noErr;
  }
  void Cleanup() override {
    state = 1;
    core.close();
    AUEffectBase::Cleanup();
  }
  OSStatus Reset(AudioUnitScope, AudioUnitElement) override {
    ++requestedReset;
    return noErr;
  }
  OSStatus RenderBus(AudioUnitRenderActionFlags &flags,
                     const AudioTimeStamp &time, UInt32 bus,
                     UInt32 frames) override {
    // The SDK can replace the output list with the input during in-place
    // rendering. On failure it skips the copy back to the original planes.
    const auto prepared = GetOutput0().GetBufferListOrError();
    if (!prepared) {
      flags |= kAudioUnitRenderAction_OutputIsSilence;
      return prepared.error();
    }
    const auto &out = *prepared;
    std::array<void *, 2> destinations{};
    for (size_t j = 0; j < destinations.size() && j < out.mNumberBuffers; ++j) {
      const auto &plane = out.mBuffers[j];
      if (frames <= plane.mDataByteSize / sizeof(float))
        destinations[j] = plane.mData;
    }
    auto status = renderBlock(flags, time, bus, frames);
    if (status != noErr) {
      for (auto dest : destinations)
        if (dest)
          std::memset(dest, 0, size_t(frames) * sizeof(float));
      flags |= kAudioUnitRenderAction_OutputIsSilence;
    }
    return status;
  }

private:
  OSStatus renderBlock(AudioUnitRenderActionFlags &flags,
                       const AudioTimeStamp &time, UInt32 bus, UInt32 frames) {
    Access access(busy);
    if (!access.acquired)
      return kAudioUnitErr_CannotDoInCurrentContext;
    const auto epoch = requestedReset.load();
    if (renderedReset != epoch) {
      syncEvents(epoch);
      ResetRenderTime();
      if (lf_reset(core.audio) != 0)
        return kAudio_ParamError;
      renderedReset = epoch;
      ++resets;
    }
    auto status = AUEffectBase::RenderBus(flags, time, bus, frames);
    // A failed pull or processing call must not cache this timestamp.
    if (status != noErr)
      ResetRenderTime();
    return status;
  }

public:
  bool ShouldBypassEffect() override { return false; }
  bool SupportsTail() override { return true; }
  Float64 GetTailTime() override {
    auto r = GetSampleRate();
    return lf::rateOK(r) ? lf::tail(r) / r : 0;
  }
  OSStatus GetParameterInfo(AudioUnitScope s, AudioUnitParameterID id,
                            AudioUnitParameterInfo &p) override {
    auto j = lf::ordinal(id);
    if (s || j < 0)
      return invalid;
    const CFStringRef names[] = {CFSTR("Formant 1"), CFSTR("Formant 2"),
                                 CFSTR("Brightness"), CFSTR("Output gain"),
                                 CFSTR("Bypass")};
    auto spec = lf::param(j);
    p = {};
    p.unit = j < 2    ? kAudioUnitParameterUnit_RelativeSemiTones
             : j == 4 ? kAudioUnitParameterUnit_Boolean
                      : kAudioUnitParameterUnit_Decibels;
    p.minValue = spec.minimum;
    p.maxValue = spec.maximum;
    p.defaultValue = spec.initial;
    p.flags =
        kAudioUnitParameterFlag_IsReadable | kAudioUnitParameterFlag_IsWritable;
    FillInParameterName(p, names[j], false);
    if (j < 4)
      p.flags |= kAudioUnitParameterFlag_CanRamp;
    return noErr;
  }
  OSStatus GetParameter(AudioUnitParameterID id, AudioUnitScope s,
                        AudioUnitElement e, float &out) override {
    auto j = lf::ordinal(id);
    if (s || e || j < 0)
      return invalid;
    out = value(current[j].load());
    return noErr;
  }
  OSStatus SetParameter(AudioUnitParameterID id, AudioUnitScope s,
                        AudioUnitElement e, float v, UInt32 offset) override {
    auto j = lf::ordinal(id);
    if (s || e || j < 0)
      return invalid;
    if (!std::isfinite(v))
      return noErr;
    auto x = clampValue(id, v);
    if (offset) {
      Access access(busy);
      if (!access.acquired)
        return kAudioUnitErr_CannotDoInCurrentContext;
      syncEvents(requestedReset.load());
      return core.audio && core.events.put({offset, id, 0, 0, x, x})
                 ? OSStatus(noErr)
                 : OSStatus(kAudio_ParamError);
    }
    request(j, x);
    return noErr;
  }
  OSStatus ScheduleParameter(const AudioUnitParameterEvent *events,
                             UInt32 count) override {
    if (!core.audio)
      return kAudioUnitErr_Uninitialized;
    if (count && !events)
      return kAudio_ParamError;
    Access access(busy);
    if (!access.acquired)
      return kAudioUnitErr_CannotDoInCurrentContext;
    syncEvents(requestedReset.load());
    // Validate the entire batch before overwriting any scheduled point.
    auto result = translate(events, count, false);
    return result ? result : translate(events, count, true);
  }
  OSStatus translate(const AudioUnitParameterEvent *events, UInt32 count,
                     bool commit) {
    for (unsigned i = 0; i < count; i++) {
      auto &event = events[i];
      auto id = event.parameter;
      if (event.scope || event.element || lf::ordinal(id) < 0)
        continue;
      LFEvent item{};
      item.id = id;
      if (event.eventType == kParameterEvent_Immediate) {
        auto s = event.eventValues.immediate;
        if (!std::isfinite(s.value))
          continue;
        item.offset = s.bufferOffset;
        item.start = item.target = clampValue(id, s.value);
      } else if (event.eventType == kParameterEvent_Ramped && id != 104) {
        auto r = event.eventValues.ramp;
        if (!std::isfinite(r.startValue) || !std::isfinite(r.endValue))
          continue;
        if (!r.durationInFrames)
          return kAudio_ParamError;
        auto age =
            uint32_t(std::max<int64_t>(0, -int64_t(r.startBufferOffset)));
        item.offset = std::max(0, r.startBufferOffset);
        item.target = clampValue(id, r.endValue);
        item.start = item.target;
        if (age < r.durationInFrames) {
          item.kind = 1;
          item.duration = r.durationInFrames - age;
          auto v = clampValue(id, r.startValue);
          item.start = v + (item.target - v) * double(age) / r.durationInFrames;
        }
      } else
        return kAudio_ParamError;
      if (item.offset >= core.cfg.max_frames ||
          (commit && !core.events.put(item)))
        return kAudio_ParamError;
    }
    return noErr;
  }
  OSStatus ProcessBufferLists(AudioUnitRenderActionFlags &flags,
                              const AudioBufferList &in, AudioBufferList &out,
                              UInt32 frames) override {
    auto channels = core.cfg.channels;
    if (in.mNumberBuffers != channels || out.mNumberBuffers != channels ||
        frames > core.cfg.max_frames)
      return formatError;
    LFBlock b{};
    b.frames = frames;
    auto all = (1u << channels) - 1;
    if (flags & kAudioUnitRenderAction_OutputIsSilence)
      b.silent_in = all;
    for (unsigned j = 0; j < channels; j++) {
      if (frames > out.mBuffers[j].mDataByteSize / sizeof(float) ||
          (!b.silent_in &&
           frames > in.mBuffers[j].mDataByteSize / sizeof(float)))
        return kAudio_ParamError;
      b.input[j] = static_cast<float *>(in.mBuffers[j].mData);
      b.output[j] = static_cast<float *>(out.mBuffers[j].mData);
    }
    std::array<uint64_t, 5> before;
    for (unsigned j = 0; j < 5; j++) {
      before[j] = current[j].load();
      if ((consumed[j] >> 32) != (before[j] >> 32)) {
        double v = value(before[j]);
        core.events.put({0, 100 + j, 0, 0, v, v}, false);
      }
    }
    LFDisplay report{};
    if (!core.process(b, report))
      return kAudio_ParamError;
    lf::Values v;
    lf_audio_values(core.audio, v.data());
    consumed = before;
    for (int j = 0; j < 5; j++)
      if (value(before[j]) != float(v[j])) {
        auto next = (before[j] & 0xffffffff00000000ull) |
                    std::bit_cast<uint32_t>(float(v[j]));
        current[j].compare_exchange_strong(before[j], next);
      }
    if (report.silent_out == all)
      flags |= kAudioUnitRenderAction_OutputIsSilence;
    else
      flags &= ~kAudioUnitRenderAction_OutputIsSilence;
    return noErr;
  }
  OSStatus GetPropertyInfo(AudioUnitPropertyID id, AudioUnitScope s,
                           AudioUnitElement e, UInt32 &size,
                           bool &write) override {
    if (!s && !e && (id == displayProperty || id == cocoa)) {
      size = id == cocoa ? sizeof(AudioUnitCocoaViewInfo) : sizeof(Telemetry);
      write = false;
      return noErr;
    }
    return AUEffectBase::GetPropertyInfo(id, s, e, size, write);
  }
  OSStatus GetProperty(AudioUnitPropertyID id, AudioUnitScope s,
                       AudioUnitElement e, void *data) override {
    if (!s && !e) {
      if (id == cocoa) {
        auto url =
            [NSBundle bundleForClass:[LFAudioUnitFactory class]].bundleURL;
        if (!url)
          return kAudioUnitErr_InvalidProperty;
        auto info = static_cast<AudioUnitCocoaViewInfo *>(data);
        info->mCocoaAUViewBundleLocation = (__bridge_retained CFURLRef)url;
        info->mCocoaAUViewClass[0] =
            CFStringCreateCopy(nullptr, CFSTR("LFAudioUnitFactory"));
        return noErr;
      }
      if (id == displayProperty) {
        Telemetry t{};
        t.state = state.load();
        t.generation = generation.load();
        t.reset = resets.load();
        t.rejected = rejected.load();
        if (core.control)
          lf_read(core.control, nullptr, &t.data);
        std::memcpy(data, &t, sizeof(t));
        return noErr;
      }
      if (id == bypass) {
        *static_cast<UInt32 *>(data) = value(current[4].load()) >= 0.5f;
        return noErr;
      }
    }
    return AUEffectBase::GetProperty(id, s, e, data);
  }
  OSStatus SetProperty(AudioUnitPropertyID id, AudioUnitScope s,
                       AudioUnitElement e, const void *data,
                       UInt32 size) override {
    if (id == bypass && !s && !e) {
      if (size != 4 || !data)
        return kAudioUnitErr_InvalidPropertyValue;
      request(4, *static_cast<const UInt32 *>(data) ? 1.f : 0.f);
      AudioUnitParameter parameter{GetComponentInstance(), 104,
                                   kAudioUnitScope_Global, 0};
      AUParameterListenerNotify(nullptr, nullptr, &parameter);
      return noErr;
    }
    return AUEffectBase::SetProperty(id, s, e, data, size);
  }
  OSStatus SaveState(CFPropertyListRef *out) override {
    lf::Payload bytes{};
    if (!out || lf_encode(settings().data(), bytes.data(), bytes.size()))
      return kAudio_ParamError;
    AUPreset preset{};
    if (auto status = DispatchGetProperty(kAudioUnitProperty_PresentPreset,
                                          kAudioUnitScope_Global, 0, &preset))
      return status;
    NSString *name = CFBridgingRelease(preset.presetName);
    *out = CFBridgingRetain(@{
      @"version" : @0,
      @"type" : @(uint32_t('aufx')),
      @"subtype" : @(uint32_t('LvFm')),
      @"manufacturer" : @(uint32_t('Smnl')),
      @"name" : name ?: defaultPresetName,
      @"data" : [NSData dataWithBytes:bytes.data() length:bytes.size()]
    });
    return noErr;
  }
  OSStatus RestoreState(CFPropertyListRef stateData) override {
    auto status = restorePayload(stateData);
    if (status)
      ++rejected;
    return status;
  }
  OSStatus restorePayload(CFPropertyListRef stateData) {
    NSDictionary *dict = (__bridge NSDictionary *)stateData;
    if (![dict isKindOfClass:NSDictionary.class] ||
        ![@(uint32_t('aufx')) isEqual:dict[@"type"]] ||
        ![@(uint32_t('LvFm')) isEqual:dict[@"subtype"]] ||
        ![@(uint32_t('Smnl')) isEqual:dict[@"manufacturer"]])
      return kAudioUnitErr_InvalidPropertyValue;
    NSData *data = dict[@"data"];
    lf::Values v;
    if (![data isKindOfClass:NSData.class] || data.length > 3080 ||
        lf_decode(static_cast<const uint8_t *>(data.bytes), data.length,
                  v.data()))
      return kAudioUnitErr_InvalidPropertyValue;
    NSString *name = dict[@"name"];
    if (name && ![name isKindOfClass:NSString.class])
      return kAudioUnitErr_InvalidPropertyValue;
    if (!core.recall(v))
      return kAudioUnitErr_InvalidPropertyValue;
    for (int j = 0; j < 5; j++)
      request(j, v[j]);
    NewCustomPresetSet({-1, (__bridge CFStringRef)(name ?: defaultPresetName)});
    ++generation;
    PropertyChanged(kAudioUnitProperty_PresentPreset, kAudioUnitScope_Global,
                    0);
    return noErr;
  }
};
// AUBase::DoReset writes the render timestamp before the virtual Reset.
// Route the selector directly to the atomic request, leaving timestamps to
// RenderBus.
struct UnitLookup {
  static OSStatus reset(void *self, AudioUnitScope scope,
                        AudioUnitElement element) {
    auto *instance = static_cast<AudioComponentPlugInInstance *>(self);
    // APFactory constructs LiveFormant in mInstanceStorage at Open.
    return reinterpret_cast<LiveFormant *>(&instance->mInstanceStorage)
        ->Reset(scope, element);
  }
  static AudioComponentMethod Lookup(SInt16 selector) {
    if (selector == kAudioUnitResetSelect)
      return reinterpret_cast<AudioComponentMethod>(reset);
    return AUBaseLookup::Lookup(selector);
  }
};
template <class Unit> using UnitFactory = APFactory<UnitLookup, Unit>;
AUSDK_COMPONENT_ENTRY(UnitFactory, LiveFormant)
@interface LFUnitContainer : NSView
@property AudioUnit unit;
@property void *child;
@property uint64_t sequence;
@property UInt32 generation;
@property UInt32 stream;
@property UInt32 resets;
@property UInt32 rejected;
@property BOOL seen;
@property AUParameterListenerRef listener;
@end
static AudioUnitParameter descriptor(AudioUnit unit, uint32_t id) {
  return {unit, id, 0, 0};
}
static int32_t gesture(void *c, uint32_t id, AudioUnitEventType type) {
  auto parent = (__bridge LFUnitContainer *)c;
  AudioUnitEvent event{};
  event.mEventType = type;
  event.mArgument.mParameter = descriptor(parent.unit, id);
  return AUEventListenerNotify(nullptr, nullptr, &event);
}
static int32_t beginEdit(void *c, uint32_t id) {
  return gesture(c, id, kAudioUnitEvent_BeginParameterChangeGesture);
}
static int32_t performEdit(void *c, uint32_t id, double x) {
  auto p = (__bridge LFUnitContainer *)c;
  auto param = descriptor(p.unit, id);
  return AUParameterSet(nullptr, nullptr, &param, x, 0);
}
static int32_t endEdit(void *c, uint32_t id) {
  return gesture(c, id, kAudioUnitEvent_EndParameterChangeGesture);
}
static void syncParameters(void *c, void *, const AudioUnitParameter *,
                           AudioUnitParameterValue) {
  auto p = (__bridge LFUnitContainer *)c;
  if (!p.child)
    return;
  lf::Values v;
  float x;
  for (int j = 0; j < 5; ++j) {
    if (AudioUnitGetParameter(p.unit, j + 100, 0, 0, &x))
      return;
    v[j] = x;
  }
  lf_view_sync(p.child, v.data(), nullptr);
}
static void poll(void *c) {
  auto p = (__bridge LFUnitContainer *)c;
  Telemetry t{};
  UInt32 bytes = sizeof(t);
  if (AudioUnitGetProperty(p.unit, displayProperty, 0, 0, &t, &bytes) ||
      bytes != sizeof(t))
    return;
  if (p.resets != t.reset) {
    p.resets = t.reset;
    p.sequence = 0;
    p.stream = 3;
    lf_view_stream(p.child, 3);
  }
  if (p.stream != t.state) {
    p.stream = t.state;
    p.sequence = 0;
    lf_view_stream(p.child, t.state);
  }
  if (!p.seen) {
    p.seen = YES;
    p.generation = t.generation;
    p.rejected = t.rejected;
    if (!(t.data.flags & 16))
      p.sequence = t.data.sequence;
  }
  if (p.rejected != t.rejected) {
    p.rejected = t.rejected;
    lf_view_rejected(p.child);
  }
  if (p.generation != t.generation) {
    p.generation = t.generation;
    lf_view_recall(p.child);
    syncParameters(c, nullptr, nullptr, 0);
  }
  if (t.state == 3 && t.data.sequence && t.data.sequence != p.sequence) {
    p.sequence = t.data.sequence;
    lf_view_sync(p.child, nullptr, &t.data);
  }
}
@implementation LFUnitContainer
- (void)dealloc {
  if (_listener)
    AUListenerDispose(_listener);
  if (_child) {
    auto child = _child;
    _child = nullptr;
    lf_view_destroy(child);
  }
}
@end
@implementation LFAudioUnitFactory
- (unsigned)interfaceVersion {
  return 0;
}
- (NSString *)description {
  return @"Live Formant";
}
- (NSView *)uiViewForAudioUnit:(AudioUnit)au withSize:(NSSize)size {
  if (!au)
    return nil;
  LFUnitContainer *p =
      [[LFUnitContainer alloc] initWithFrame:NSMakeRect(0, 0, 760, 488)];
  p.unit = au;
  void *context = (__bridge void *)p;
  LFSink sink{context, beginEdit, performEdit, endEdit};
  void *child = nullptr;
  if (lf_view_create(context, 1., lf_locale(), &sink, &child))
    return nil;
  p.child = child;
  AUParameterListenerRef listener = nullptr;
  if (!AUListenerCreate(syncParameters, context, CFRunLoopGetMain(),
                        kCFRunLoopDefaultMode, 1. / 30, &listener)) {
    p.listener = listener;
    for (int j = 0; j < 5; j++) {
      auto param = descriptor(au, j + 100);
      AUListenerAddParameter(listener, nullptr, &param);
    }
  }
  syncParameters(context, nullptr, nullptr, 0);
  lf_view_watch(child, poll);
  poll(context);
  return p;
}
@end
