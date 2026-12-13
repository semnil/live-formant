#pragma once
#include "live_formant.h"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <vector>

static_assert(sizeof(LFConfig) == 16 && sizeof(LFParameter) == 32 &&
              sizeof(LFBlock) == 56 && sizeof(LFEvent) == 32 &&
              sizeof(LFDisplay) == 48);
namespace lf {
using Values = std::array<double, 5>;
using Payload = std::array<uint8_t, 68>;
inline bool rateOK(double rate) {
  return rate == 44100 || rate == 48000 || rate == 88200 || rate == 96000;
}
inline LFParameter param(int j) {
  LFParameter p{};
  lf_parameter(j, &p);
  return p;
}
inline int ordinal(uint32_t id) {
  return id >= 100 && id < 105 ? int(id - 100) : -1;
}
inline uint32_t tail(uint32_t rate) { return (rate * 32 + 999) / 1000; }

// Reuse one slot per (offset, parameter). Last writer wins. Compact in place.
class Timeline {
  std::vector<LFEvent> slots;
  std::vector<uint8_t> used;
  size_t high = 0;

public:
  bool reserve(uint32_t frames) noexcept {
    try {
      slots.resize(size_t(frames) * 5);
      used.assign(slots.size(), 0);
      high = 0;
      return true;
    } catch (...) {
      return false;
    }
  }
  bool put(LFEvent e, bool replace = true) {
    auto j = ordinal(e.id);
    if (j < 0 || e.offset >= slots.size() / 5)
      return false;
    const size_t k = size_t(e.offset) * 5 + j;
    if (!replace && used[k])
      return true;
    slots[k] = e;
    used[k] = 1;
    high = std::max(high, k + 1);
    return true;
  }
  void clear() {
    std::fill_n(used.begin(), high, 0);
    high = 0;
  }
  bool consume(LFBlock &block) {
    if (high > 5ull * std::max(1u, block.frames)) {
      clear();
      return false;
    }
    block.count = 0;
    block.events = slots.data();
    for (size_t i = 0; i < high; ++i)
      if (used[i]) {
        slots[block.count++] = slots[i];
        used[i] = 0;
      }
    high = 0;
    return true;
  }
};
class Core {
public:
  void *audio = nullptr, *control = nullptr;
  LFConfig cfg{};
  Values saved{};
  Timeline events;
  Core() = default;
  Core(const Core &) = delete;
  ~Core() { close(); }
  void close() {
    if (audio) {
      lf_read(control, saved.data(), nullptr);
      lf_stop(audio);
      lf_destroy(audio, control);
      audio = control = nullptr;
    }
  }
  bool prepare(double rate, uint32_t frames, uint32_t ch) {
    if (!rateOK(rate) || !frames || frames > UINT32_MAX / 5 || ch < 1 || ch > 2)
      return false;
    close();
    cfg = {uint32_t(rate), frames, ch, 0};
    if (!events.reserve(frames) || lf_create(&cfg, &audio, &control))
      return false;
    return !lf_values(control, saved.data()) && !lf_start(audio);
  }
  Values snapshot() {
    Values result = saved;
    if (control)
      lf_read(control, result.data(), nullptr);
    return result;
  }
  bool recall(const Values &values) {
    if (control && lf_values(control, values.data()))
      return false;
    saved = values;
    return true;
  }
  bool process(LFBlock &b, LFDisplay &report) {
    if (!audio || b.frames > cfg.max_frames || !events.consume(b) ||
        lf_process(audio, &b, &report) < 0) {
      for (auto out : b.output)
        if (out && b.frames <= cfg.max_frames)
          std::fill_n(out, b.frames, 0.f);
      return false;
    }
    return true;
  }
};
} // namespace lf
