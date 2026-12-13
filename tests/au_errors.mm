// Only the test copy of the AU adapter uses the wrappers below.
#undef lf_parameter
#undef lf_reset
#include "../native/live_formant.h"
#include <AudioToolbox/AudioToolbox.h>
#include <algorithm>
#include <array>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <future>
#include <semaphore>

extern "C" void *LiveFormantFactory(const AudioComponentDescription *);

namespace {
using namespace std::chrono_literals;
constexpr UInt32 frames = 16;
constexpr float guard = 0.875f;
std::binary_semaphore insideSchedule{0}, resumeSchedule{0};
thread_local bool pauseSchedule = false;
bool failReset = false;
int resets = 0;
int failures = 0;

void check(bool ok, const char *step) {
  if (!ok) {
    std::fprintf(stderr, "Failed: %s\n", step);
    std::exit(1);
  }
}

struct Input {
  bool fail = false;
  unsigned calls = 0;
  static OSStatus pull(void *ctx, AudioUnitRenderActionFlags *,
                       const AudioTimeStamp *, UInt32, UInt32 count,
                       AudioBufferList *list) {
    auto &input = *static_cast<Input *>(ctx);
    ++input.calls;
    if (input.fail)
      return kAudioUnitErr_NoConnection;
    for (UInt32 j = 0; j < list->mNumberBuffers; ++j) {
      auto *plane = static_cast<float *>(list->mBuffers[j].mData);
      if (!plane)
        return kAudio_ParamError;
      std::fill_n(plane, count, 0.25f);
    }
    return noErr;
  }
};
} // namespace

// The scheduling thread looks up the range while holding the timeline.
extern "C" int32_t test_parameter(uint32_t index, LFParameter *out) {
  if (pauseSchedule) {
    pauseSchedule = false;
    insideSchedule.release();
    resumeSchedule.acquire();
  }
  return lf_parameter(index, out);
}

extern "C" int32_t test_reset(void *audio) {
  ++resets;
  return failReset ? -1 : lf_reset(audio);
}

int main() {
  AudioComponentDescription desc{'aufx', 'LvFm', 'Smnl', 0, 0};
  auto component = AudioComponentRegister(
      &desc, CFSTR("semnil: Live Formant"), 256,
      reinterpret_cast<AudioComponentFactoryFunction>(LiveFormantFactory));
  AudioUnit unit = nullptr;
  check(component && !AudioComponentInstanceNew(component, &unit), "create AU");
  AudioStreamBasicDescription format{
      48000.,
      kAudioFormatLinearPCM,
      UInt32(kAudioFormatFlagsNativeFloatPacked) |
          kAudioFormatFlagIsNonInterleaved,
      4,
      1,
      4,
      2,
      32,
      0};
  for (auto scope : {kAudioUnitScope_Input, kAudioUnitScope_Output})
    check(!AudioUnitSetProperty(unit, kAudioUnitProperty_StreamFormat, scope, 0,
                                &format, sizeof(format)),
          "stereo format");
  Input input;
  AURenderCallbackStruct cb{Input::pull, &input};
  check(!AudioUnitSetProperty(unit, kAudioUnitProperty_SetRenderCallback,
                              kAudioUnitScope_Input, 0, &cb, sizeof(cb)),
        "connect input");
  check(!AudioUnitSetParameter(unit, 104, 0, 0, 1, 0) &&
            !AudioUnitInitialize(unit),
        "initialize in bypass");

  auto render = [&](const char *path, int sample, OSStatus expected) {
    AudioTimeStamp time{};
    time.mFlags = kAudioTimeStampSampleTimeValid;
    time.mSampleTime = sample;
    AudioUnitRenderActionFlags flags = kAudioOfflineUnitRenderAction_Render;
    std::array<float, frames + 2> left, right;
    left.fill(guard);
    right.fill(guard);
    struct {
      AudioBufferList list;
      AudioBuffer right;
    } buffers{{2, {{1, frames * sizeof(float), left.data() + 1}}},
              {1, frames * sizeof(float), right.data() + 1}};
    auto status =
        AudioUnitRender(unit, &flags, &time, 0, frames, &buffers.list);
    bool silent = flags & kAudioUnitRenderAction_OutputIsSilence;
    bool pass = status == expected && silent == (expected != noErr) &&
                (flags & kAudioOfflineUnitRenderAction_Render);
    for (const auto *plane : {&left, &right}) {
      pass &= plane->front() == guard && plane->back() == guard;
      for (unsigned i = 1; i <= frames; ++i)
        pass &= (*plane)[i] == (expected == noErr ? 0.25f : 0.f);
    }
    if (!pass) {
      ++failures;
      std::fprintf(stderr,
                   "%s: status %d, silence %d, first samples %.3f %.3f\n", path,
                   int(status), silent, left[1], right[1]);
    }
  };

  render("normal", 0, noErr);
  auto schedule = std::async(std::launch::async, [&] {
    AudioUnitParameterEvent event{};
    event.parameter = 100;
    event.eventType = kParameterEvent_Immediate;
    event.eventValues.immediate = {1, 0.f};
    pauseSchedule = true;
    return AudioUnitScheduleParameters(unit, &event, 1);
  });
  check(insideSchedule.try_acquire_for(2s), "scheduler acquired timeline");
  render("busy", frames, kAudioUnitErr_CannotDoInCurrentContext);
  resumeSchedule.release();
  check(schedule.get() == noErr && input.calls == 1,
        "no pull during contention");
  render("retry after contention", frames, noErr);

  check(!AudioUnitReset(unit, 0, 0), "request reset");
  failReset = true;
  render("failed reset", 2 * frames, kAudio_ParamError);
  check(resets == 1 && input.calls == 2, "reset failed before pull");
  failReset = false;
  render("retry reset", 2 * frames, noErr);
  check(resets == 2, "retry pending reset");

  input.fail = true;
  render("upstream error", 3 * frames, kAudioUnitErr_NoConnection);
  input.fail = false;
  render("retry input", 3 * frames, noErr);
  check(!AudioUnitSetParameter(unit, 103, 0, 0, -6.f, frames + 1),
        "schedule outside this block");
  render("invalid timeline", 4 * frames, kAudio_ParamError);
  render("retry timeline", 4 * frames, noErr);
  check(!AudioUnitUninitialize(unit) && !AudioComponentInstanceDispose(unit),
        "dispose AU");
  return failures ? 1 : 0;
}
