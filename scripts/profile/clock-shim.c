// Counts how often a program's main thread reads the clock, and from where.
//
// clock-reads.sh builds this and loads it into the app with LD_PRELOAD. Counting
// starts 15 s after the first read and lasts 20 s; then the count and the call
// stacks of every sixteenth read go to the file CLOCK_READS names, with the
// program's mappings to tell the addresses by.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <execinfo.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/syscall.h>

#define DEPTH 14
#define SLOTS 4096

struct slot {
  void *frames[DEPTH];
  int depth;
  unsigned long count;
};

static struct slot slots[SLOTS];
static unsigned long calls;
static int (*real)(clockid_t, struct timespec *);
static __thread int inside;
static pid_t main_thread;

static void dump(void) {
  const char *path = getenv("CLOCK_READS");
  FILE *out = fopen(path ? path : "clock-reads.txt", "w");
  if (!out) return;
  fprintf(out, "calls %lu\n", calls);
  for (int i = 0; i < SLOTS; i++) {
    if (!slots[i].count) continue;
    fprintf(out, "stack %lu", slots[i].count);
    for (int f = 0; f < slots[i].depth; f++) fprintf(out, " %p", slots[i].frames[f]);
    fprintf(out, "\n");
  }
  FILE *maps = fopen("/proc/self/maps", "r");
  char line[512];
  while (maps && fgets(line, sizeof line, maps)) {
    if (strstr(line, "r-xp")) fprintf(out, "map %s", line);
  }
  if (maps) fclose(maps);
  fclose(out);
}

int clock_gettime(clockid_t id, struct timespec *ts) {
  if (!real) {
    real = dlsym(RTLD_NEXT, "clock_gettime");
    main_thread = getpid();
  }
  if (!inside && syscall(SYS_gettid) == main_thread) {
    inside = 1;
    unsigned long n = __sync_add_and_fetch(&calls, 1);
    if (n % 16 == 0) {
      // The first two frames are this function and the one that reads.
      void *frames[DEPTH + 2];
      int depth = backtrace(frames, DEPTH + 2);
      unsigned long hash = 1469598103934665603UL;
      for (int f = 2; f < depth; f++) hash = (hash ^ (unsigned long)frames[f]) * 1099511628211UL;
      struct slot *slot = &slots[hash % SLOTS];
      if (!slot->count && depth > 2) {
        slot->depth = depth - 2;
        memcpy(slot->frames, frames + 2, sizeof(void *) * (depth - 2));
      }
      slot->count++;
    }
    inside = 0;
  }
  int result = real(id, ts);
  static time_t start;
  static int stage;
  if (id == CLOCK_MONOTONIC && ts) {
    if (!start) start = ts->tv_sec;
    if (stage == 0 && ts->tv_sec - start >= 15) {
      // What the app did while it opened does not count.
      stage = 1;
      calls = 0;
      memset(slots, 0, sizeof slots);
    } else if (stage == 1 && ts->tv_sec - start >= 35) {
      stage = 2;
      dump();
    }
  }
  return result;
}
