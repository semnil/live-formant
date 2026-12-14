#include "common.hpp"
#include "pluginterfaces/base/ibstream.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include "pluginterfaces/vst/ivstdataexchange.h"
#include "pluginterfaces/vst/ivstparameterchanges.h"
#include "public.sdk/source/main/pluginfactory.h"
#include "public.sdk/source/vst/vstaudioeffect.h"
#include "public.sdk/source/vst/vsteditcontroller.h"

using namespace Steinberg;
using namespace Steinberg::Vst;
namespace {
const FUID processorID(0x7826752C, 0x2DAD431E, 0xB49AE544, 0x5DA912E3);
const FUID controllerID(0x3476AC0D, 0x541A4386, 0xBF465D07, 0x2629C991);
bool load(IBStream *s, lf::Values &v) {
  if (!s)
    return false;
  std::array<uint8_t, 3081> bytes;
  int32 n = 0;
  while (n < int32(bytes.size())) {
    int32 got = 0;
    auto r = s->read(bytes.data() + n, int32(bytes.size()) - n, &got);
    if (got < 0 || got > int32(bytes.size()) - n)
      return false;
    n += got;
    if (!got || r != kResultOk)
      break;
  }
  return !lf_decode(bytes.data(), n, v.data());
}
class Processor final : public AudioEffect {
  lf::Core core;
  uint32 channels = 2;
  IPtr<IDataExchangeHandler> exchange;
  DataExchangeQueueID queue = InvalidDataExchangeQueueID;
  double peak = 0;
  uint32 warnings = 0;
  bool active = false, configured = false, restart = false;
  bool send(const LFDisplay &d) {
    DataExchangeBlock block{};
    if (exchange->lockBlock(queue, &block) != kResultTrue)
      return false;
    bool valid = block.data && block.size == sizeof(d);
    if (valid)
      std::memcpy(block.data, &d, sizeof(d));
    return exchange->freeBlock(queue, block.blockID, valid) == kResultTrue &&
           valid;
  }
  void publish(LFDisplay d) {
    if (!exchange || queue == InvalidDataExchangeQueueID)
      return;
    peak = std::max(peak, d.peak);
    warnings |= d.flags & (8 | 64);
    // No empty render publishes a display. Reserve an all-zero block as
    // a restart marker and retry it before any post-reset readings.
    if (restart && !send({}))
      return;
    restart = false;
    d.peak = peak;
    d.flags |= warnings;
    if (send(d)) {
      peak = 0;
      warnings = 0;
    }
  }
  static tresult reject(ProcessData &d) {
    if (d.numSamples > 0 && d.numOutputs == 1 && d.outputs &&
        d.symbolicSampleSize == kSample32) {
      auto &out = d.outputs[0];
      if (out.channelBuffers32 && out.numChannels >= 1 &&
          out.numChannels <= 2) {
        out.silenceFlags = 0;
        for (int j = 0; j < out.numChannels; j++) {
          auto dest = out.channelBuffers32[j];
          if (dest && uintptr_t(dest) % alignof(float) == 0) {
            std::fill_n(dest, d.numSamples, 0.f);
            out.silenceFlags |= 1u << j;
          }
        }
      }
    }
    return kResultFalse;
  }
  bool automation(IParameterChanges *changes, uint32 frames) {
    if (!changes)
      return true;
    lf::Values previous;
    if (lf_audio_values(core.audio, previous.data()))
      return false;
    for (int32 i = 0; i < changes->getParameterCount(); i++) {
      auto q = changes->getParameterData(i);
      if (!q)
        continue;
      auto id = q->getParameterId();
      int j = lf::ordinal(id);
      if (j < 0)
        continue;
      int32 last = -1, point = -1;
      auto target = previous[j];
      auto emit = [&]() {
        if (point < 0)
          return true;
        const auto span = uint32(point - last);
        if (j == 4 || span == 1 || !frames)
          return core.events.put({uint32(point), id, 0, 0, target, target});
        const double first = previous[j] + (target - previous[j]) / span;
        return core.events.put(
            {uint32(last + 1), id, 1, span - 1, first, target});
      };
      for (int k = 0; k < q->getPointCount(); k++) {
        int32 offset = 0;
        double u = 0;
        if (q->getPoint(k, offset, u) != kResultTrue || !std::isfinite(u))
          continue;
        if (!frames)
          offset = 0;
        if (offset < 0 || offset < point ||
            uint32(offset) >= std::max(frames, 1u))
          return false;
        if (offset != point && point >= 0) {
          if (!emit())
            return false;
          last = point;
          previous[j] = target;
        }
        point = offset;
        target = lf_physical(id, u);
      }
      if (!emit())
        return false;
    }
    return true;
  }

public:
  Processor() { setControllerClass(controllerID); }
  static FUnknown *create(void *) {
    return static_cast<IAudioProcessor *>(new (std::nothrow) Processor);
  }
  tresult PLUGIN_API initialize(FUnknown *ctx) override {
    auto r = AudioEffect::initialize(ctx);
    if (r != kResultOk)
      return r;
    addAudioInput(STR16("Input"), SpeakerArr::kStereo);
    addAudioOutput(STR16("Output"), SpeakerArr::kStereo);
    return kResultOk;
  }
  tresult PLUGIN_API setBusArrangements(SpeakerArrangement *in, int32 n,
                                        SpeakerArrangement *out,
                                        int32 m) override {
    if (n != 1 || m != 1 || !in || !out || *in != *out ||
        (*in != SpeakerArr::kMono && *in != SpeakerArr::kStereo))
      return kResultFalse;
    auto result = AudioEffect::setBusArrangements(in, n, out, m);
    if (result == kResultTrue)
      channels = *in == SpeakerArr::kMono ? 1 : 2;
    return result;
  }
  tresult PLUGIN_API canProcessSampleSize(int32 size) override {
    return size == kSample32 ? kResultTrue : kResultFalse;
  }
  tresult PLUGIN_API setupProcessing(ProcessSetup &s) override {
    if (active)
      return kResultFalse;
    configured = false;
    if (!lf::rateOK(s.sampleRate) || s.symbolicSampleSize != kSample32 ||
        s.maxSamplesPerBlock <= 0)
      return kResultFalse;
    auto result = AudioEffect::setupProcessing(s);
    configured = result == kResultOk;
    return result;
  }
  tresult PLUGIN_API setActive(TBool on) override {
    if (bool(on) == active)
      return kResultOk;
    // Some hosts activate the component after probing unsupported rates.
    // Only a successful setup can create a processor or start a stream.
    if (on && configured) {
      if (!core.prepare(processSetup.sampleRate,
                        processSetup.maxSamplesPerBlock, channels))
        return kResultFalse;
      peak = 0;
      warnings = 0;
      exchange = FUnknownPtr<IDataExchangeHandler>(getHostContext());
      if (exchange &&
          exchange->openQueue(this, sizeof(LFDisplay), 8, alignof(LFDisplay), 0,
                              &queue) != kResultOk)
        queue = InvalidDataExchangeQueueID;
    } else {
      if (exchange && queue != InvalidDataExchangeQueueID)
        exchange->closeQueue(queue);
      queue = InvalidDataExchangeQueueID;
      exchange = nullptr;
      core.close();
    }
    active = on;
    return AudioEffect::setActive(on);
  }
  tresult PLUGIN_API setProcessing(TBool on) override {
    if (on) {
      if (!active || !core.audio || lf_reset(core.audio))
        return kResultFalse;
      peak = 0;
      warnings = 0;
      restart = true;
    }
    return kResultOk;
  }
  uint32 PLUGIN_API getTailSamples() override {
    return configured ? lf::tail(uint32(processSetup.sampleRate)) : 0;
  }
  uint32 PLUGIN_API getLatencySamples() override { return 0; }
  tresult PLUGIN_API process(ProcessData &d) override {
    if (!active || !core.audio || d.numSamples < 0 ||
        uint32(d.numSamples) > core.cfg.max_frames)
      return reject(d);
    LFBlock b{};
    b.frames = uint32(d.numSamples);
    if (b.frames) {
      if (d.numInputs != 1 || d.numOutputs != 1 || !d.inputs || !d.outputs ||
          d.symbolicSampleSize != kSample32)
        return reject(d);
      auto &in = d.inputs[0];
      auto &out = d.outputs[0];
      if (in.numChannels != int32(core.cfg.channels) ||
          out.numChannels != in.numChannels || !out.channelBuffers32)
        return reject(d);
      b.silent_in = uint32(in.silenceFlags) & ((1u << core.cfg.channels) - 1);
      for (int j = 0; j < in.numChannels; j++) {
        b.input[j] = in.channelBuffers32 ? in.channelBuffers32[j] : nullptr;
        b.output[j] = out.channelBuffers32[j];
      }
    }
    if (!automation(d.inputParameterChanges, b.frames)) {
      core.events.clear();
      return reject(d);
    }
    LFDisplay report{};
    if (!core.process(b, report))
      return reject(d);
    if (b.frames) {
      d.outputs[0].silenceFlags = report.silent_out;
      publish(report);
    }
    return kResultTrue;
  }
  tresult PLUGIN_API getState(IBStream *s) override {
    lf::Payload b{};
    if (!s || lf_encode(core.snapshot().data(), b.data(), b.size()))
      return kResultFalse;
    int32 n = 0;
    while (n < int32(b.size())) {
      int32 got = 0;
      if (s->write(b.data() + n, int32(b.size()) - n, &got) != kResultOk ||
          got <= 0 || got > int32(b.size()) - n)
        return kResultFalse;
      n += got;
    }
    return kResultTrue;
  }
  tresult PLUGIN_API setState(IBStream *s) override {
    lf::Values v;
    return load(s, v) && core.recall(v) ? kResultTrue : kResultFalse;
  }
};
class Controller final : public EditController, public IDataExchangeReceiver {
public:
  uint64_t generation = 0, stream = 0, resets = 0, rejected = 0;
  bool opened = false;
  LFDisplay latest{};
  static FUnknown *create(void *) {
    return static_cast<IEditController *>(new (std::nothrow) Controller);
  }
  tresult PLUGIN_API initialize(FUnknown *ctx) override {
    auto result = EditController::initialize(ctx);
    if (result != kResultTrue)
      return result;
    const TChar *names[] = {STR16("Formant 1"), STR16("Formant 2"),
                            STR16("Brightness"), STR16("Output gain"),
                            STR16("Bypass")};
    try {
      for (int j = 0; j < 5; j++) {
        auto p = lf::param(j);
        auto unit = p.unit == 1   ? STR16("semitones")
                    : p.unit == 2 ? STR16("dB")
                                  : STR16("");
        auto flags = ParameterInfo::kCanAutomate |
                     (j == 4 ? ParameterInfo::kIsBypass : 0);
        auto par = new RangeParameter(names[j], p.id, unit, p.minimum,
                                      p.maximum, p.initial, int(j == 4), flags);
        par->setPrecision(j == 4 ? 0 : 2);
        parameters.addParameter(par);
      }
    } catch (...) {
      return kOutOfMemory;
    }
    return kResultOk;
  }
  tresult PLUGIN_API setComponentState(IBStream *s) override {
    lf::Values v;
    if (!load(s, v)) {
      ++rejected;
      return kResultFalse;
    }
    for (int j = 0; j < 5; j++)
      setParamNormalized(100 + j, lf_normalized(100 + j, v[j]));
    ++generation;
    return kResultTrue;
  }
  void PLUGIN_API queueOpened(DataExchangeUserContextID, uint32,
                              TBool &background) override {
    background = false;
    opened = true;
    ++resets;
    latest = {};
    ++stream;
  }
  void PLUGIN_API queueClosed(DataExchangeUserContextID) override {
    opened = false;
    latest = {};
    ++stream;
  }
  void PLUGIN_API onDataExchangeBlocksReceived(DataExchangeUserContextID,
                                               uint32 count,
                                               DataExchangeBlock *blocks,
                                               TBool background) override {
    if (background || !blocks)
      return;
    for (uint32 i = 0; i < count; i++)
      if (blocks[i].data && blocks[i].size == sizeof(latest)) {
        LFDisplay d{};
        std::memcpy(&d, blocks[i].data, sizeof(d));
        if (!d.sequence && !d.frames) {
          latest = {};
          ++resets;
          ++stream;
          continue;
        }
        d.peak = std::max(latest.peak, d.peak);
        d.flags |= latest.flags & (8 | 64);
        latest = d;
      }
  }
  IPlugView *PLUGIN_API createView(FIDString name) override;
  DEFINE_INTERFACES
  DEF_INTERFACE(IDataExchangeReceiver)
  END_DEFINE_INTERFACES(EditController)
  DELEGATE_REFCOUNT(EditController)
};
class View final : public EditorView, public IPlugViewContentScaleSupport {
  Controller *owner;
  void *view = nullptr;
  double scale = 1;
  uint64_t seen = 0, stream = 0, resets = 0, generation = 0;
  lf::Values last{};
  bool fresh = true;
  uint64_t rejected = 0;
  static int32_t begin(void *c, uint32_t id) {
    return static_cast<View *>(c)->owner->beginEdit(id) == kResultOk ? 0 : -1;
  }
  static int32_t change(void *c, uint32_t id, double v) {
    auto ctrl = static_cast<View *>(c)->owner;
    double u = lf_normalized(id, v);
    if (ctrl->performEdit(id, u) != kResultOk)
      return -1;
    return ctrl->setParamNormalized(id, u) == kResultOk ? 0 : -1;
  }
  static int32_t end(void *c, uint32_t id) {
    return static_cast<View *>(c)->owner->endEdit(id) == kResultOk ? 0 : -1;
  }
  static void poll(void *c) {
    auto self = static_cast<View *>(c);
    auto ctrl = self->owner;
    if (!self->view)
      return;
    if (self->stream != ctrl->stream || (self->fresh && ctrl->stream)) {
      self->stream = ctrl->stream;
      self->seen = 0;
      if (self->resets != ctrl->resets || (self->fresh && ctrl->opened)) {
        self->resets = ctrl->resets;
        lf_view_stream(self->view, 3);
      }
      if (!ctrl->opened)
        lf_view_stream(self->view, 1);
    }
    if (self->fresh) {
      self->rejected = ctrl->rejected;
      if (!(ctrl->latest.flags & 16))
        self->seen = ctrl->latest.sequence;
    }
    if (self->rejected != ctrl->rejected) {
      self->rejected = ctrl->rejected;
      lf_view_rejected(self->view);
    }
    if (self->generation != ctrl->generation) {
      self->generation = ctrl->generation;
      lf_view_recall(self->view);
    }
    lf::Values v;
    for (int j = 0; j < 5; j++)
      v[j] = lf_physical(100 + j, ctrl->getParamNormalized(100 + j));
    auto &d = ctrl->latest;
    lf_view_sync(self->view,
                 (self->fresh || self->last != v) ? v.data() : nullptr,
                 (d.sequence && self->seen != d.sequence) ? &d : nullptr);
    self->fresh = false;
    self->last = v;
    self->seen = d.sequence;
    d.peak = 0;
    d.flags &= ~(8 | 64);
  }

public:
  explicit View(Controller *c) : EditorView(c), owner(c) {
    rect = ViewRect(0, 0, 760, 488);
  }
  ~View() override {
    if (view)
      removed();
  }
  tresult PLUGIN_API isPlatformTypeSupported(FIDString type) override {
#ifdef _WIN32
    auto native = kPlatformTypeHWND;
#else
    auto native = kPlatformTypeNSView;
#endif
    return type && !std::strcmp(type, native) ? kResultTrue : kResultFalse;
  }
  tresult PLUGIN_API attached(void *parent, FIDString type) override {
    if (view || isPlatformTypeSupported(type) != kResultTrue)
      return kResultFalse;
    LFSink sink{this, begin, change, end};
    if (lf_view_create(parent, scale, lf_locale(), &sink, &view))
      return kResultFalse;
    fresh = true;
    lf_view_watch(view, poll);
    poll(this);
    return EditorView::attached(parent, type);
  }
  tresult PLUGIN_API removed() override {
    if (view) {
      auto old = view;
      view = nullptr;
      lf_view_destroy(old);
    }
    return EditorView::removed();
  }
  tresult PLUGIN_API onSize(ViewRect *size) override {
    if (!size || size->getWidth() <= 0 || size->getHeight() <= 0)
      return kResultFalse;
    if (view &&
        lf_view_resize(view, size->getWidth(), size->getHeight(), scale))
      return kResultFalse;
    return EditorView::onSize(size);
  }
  tresult PLUGIN_API setContentScaleFactor(ScaleFactor factor) override {
#ifdef _WIN32
    if (!(factor >= 0.5 && factor <= 8.))
      return kResultFalse;
    scale = factor;
    ViewRect desired(0, 0, int32(std::round(760 * scale)),
                     int32(std::round(488 * scale)));
    if (plugFrame && plugFrame->resizeView(this, &desired) != kResultTrue)
      return onSize(&rect);
    return onSize(&desired);
#else
    return kResultFalse;
#endif
  }
  DEFINE_INTERFACES
  DEF_INTERFACE(IPlugViewContentScaleSupport)
  END_DEFINE_INTERFACES(EditorView)
  DELEGATE_REFCOUNT(EditorView)
};
IPlugView *Controller::createView(FIDString name) {
  return name && !std::strcmp(name, ViewType::kEditor) ? new (std::nothrow)
                                                             View(this)
                                                       : nullptr;
}
} // namespace
bool InitModule() { return true; }
bool DeinitModule() { return true; }

BEGIN_FACTORY_DEF("semnil", "https://github.com/semnil/live-formant", "")
DEF_CLASS2(INLINE_UID_FROM_FUID(processorID), PClassInfo::kManyInstances,
           kVstAudioEffectClass, "Live Formant", Vst::kDistributable,
           "Fx|Filter", LF_VERSION, kVstVersionString, Processor::create)
DEF_CLASS2(INLINE_UID_FROM_FUID(controllerID), PClassInfo::kManyInstances,
           kVstComponentControllerClass, "Live Formant Controller", 0, "",
           LF_VERSION, kVstVersionString, Controller::create)
END_FACTORY
