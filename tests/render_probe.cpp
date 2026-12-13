// Linked only by the macOS test host. The loader interposes calls from other
// images, including the packaged plug-in. Calls here still reach libSystem.
#include <atomic>
#include <cstdlib>
#include <os/lock.h>
#include <pthread.h>
#include <unistd.h>

namespace {
// The loader can reach these wrappers before thread-local storage exists.
constinit std::atomic<pthread_t> owner{nullptr};
static_assert(decltype(owner)::is_always_lock_free);
unsigned seen;
enum : unsigned { Allocate = 1, Release = 2, Lock = 4, Wait = 8, IO = 16 };
void record(unsigned bits) {
  if (auto t = owner.load(std::memory_order_relaxed); t && t == pthread_self())
    seen |= bits;
}
#define WATCH(function, flags, parameters, args)                               \
  auto probe_##function parameters {                                           \
    record(flags);                                                             \
    return function args;                                                      \
  }                                                                            \
  __attribute__((used, section("__DATA,__interpose"))) const struct {          \
    decltype(&probe_##function) replacement;                                   \
    decltype(&function) original;                                              \
  } pair_##function = {&probe_##function, &function}

WATCH(malloc, Allocate, (size_t n), (n));
WATCH(calloc, Allocate, (size_t n, size_t size), (n, size));
WATCH(realloc, Allocate | Release, (void *p, size_t size), (p, size));
WATCH(free, Release, (void *p), (p));
WATCH(pthread_mutex_lock, Lock, (pthread_mutex_t * m), (m));
WATCH(os_unfair_lock_lock, Lock, (os_unfair_lock_t m), (m));
WATCH(pthread_cond_wait, Wait, (pthread_cond_t * c, pthread_mutex_t *m),
      (c, m));
WATCH(usleep, Wait, (useconds_t t), (t));
WATCH(read, IO, (int fd, void *buf, size_t n), (fd, buf, n));
WATCH(write, IO, (int fd, const void *buf, size_t n), (fd, buf, n));
#undef WATCH
} // namespace

extern "C" void monitorRender(bool enable) {
  if (enable)
    seen = 0;
  owner.store(enable ? pthread_self() : nullptr, std::memory_order_relaxed);
}
extern "C" unsigned renderCalls() { return seen; }
