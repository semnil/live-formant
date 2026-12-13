// Test-host instrumentation for the current process only. Record categories,
// with no addresses, buffers, names or other data from the observed calls.
#define WIN32_LEAN_AND_MEAN
#include <cstdio>
#include <windows.h>

// Detours uses the architecture macros from the Windows SDK.
#include <detours.h>

namespace {
enum : unsigned { Allocate = 1, Release = 2, Lock = 4, Wait = 8, IO = 16 };
constinit thread_local unsigned seen = 0;
constinit thread_local bool measuring = false;

void record(unsigned category) {
  if (measuring)
    seen |= category;
}

#define OBSERVE(name, group, arguments, invoke)                                \
  auto real##name = &name;                                                     \
  auto WINAPI observe##name arguments {                                        \
    record(group);                                                             \
    return real##name invoke;                                                  \
  }

OBSERVE(HeapAlloc, Allocate, (HANDLE h, DWORD f, SIZE_T n), (h, f, n))
OBSERVE(HeapReAlloc, Allocate | Release,
        (HANDLE h, DWORD f, LPVOID p, SIZE_T n), (h, f, p, n))
OBSERVE(HeapFree, Release, (HANDLE h, DWORD f, LPVOID p), (h, f, p))
OBSERVE(AcquireSRWLockExclusive, Lock, (PSRWLOCK p), (p))
OBSERVE(AcquireSRWLockShared, Lock, (PSRWLOCK p), (p))
OBSERVE(EnterCriticalSection, Lock, (LPCRITICAL_SECTION p), (p))
OBSERVE(Sleep, Wait, (DWORD ms), (ms))
OBSERVE(WaitForSingleObject, Wait, (HANDLE h, DWORD ms), (h, ms))
OBSERVE(ReadFile, IO,
        (HANDLE h, LPVOID p, DWORD n, LPDWORD done, LPOVERLAPPED o),
        (h, p, n, done, o))
OBSERVE(WriteFile, IO,
        (HANDLE h, LPCVOID p, DWORD n, LPDWORD done, LPOVERLAPPED o),
        (h, p, n, done, o))
#undef OBSERVE
} // namespace

extern "C" void monitorRender(bool enable) {
  if (enable)
    seen = 0;
  measuring = enable;
}

extern "C" unsigned renderCalls() { return seen; }

// lf_host runs a single test per process. Install once on its initial thread,
// before loading either packaged format. Fail the test on incomplete coverage.
bool initializeWindowsProbe() {
  if (DetourTransactionBegin() != NO_ERROR)
    return false;
  LONG status = DetourUpdateThread(GetCurrentThread());
#define REGISTER(name)                                                         \
  if (status == NO_ERROR) {                                                    \
    status = DetourAttach(&real##name, &observe##name);                        \
    if (status != NO_ERROR)                                                    \
      std::fprintf(stderr, "Cannot monitor " #name " (%ld)\n", status);        \
  }
  REGISTER(HeapAlloc)
  REGISTER(HeapReAlloc)
  REGISTER(HeapFree)
  REGISTER(AcquireSRWLockExclusive)
  REGISTER(AcquireSRWLockShared)
  REGISTER(EnterCriticalSection)
  REGISTER(Sleep)
  REGISTER(WaitForSingleObject)
  REGISTER(ReadFile)
  REGISTER(WriteFile)
#undef REGISTER
  if (status != NO_ERROR) {
    DetourTransactionAbort();
    return false;
  }
  return DetourTransactionCommit() == NO_ERROR;
}
