// LD_PRELOAD allocation-call counter for the parser benchmarks.
//
// Counts calls the program makes into the C allocator (malloc/calloc/realloc/free and the
// aligned variants) and the bytes it requests, then writes one line at exit to
// $ALLOC_COUNT_OUT (or stderr).  The counts are properties of the program, not of
// glibc; glibc's __libc_* entry points are used only to forward the calls without
// recursing through dlsym.
//
// Build: cc -O2 -shared -fPIC -o alloccount.so alloccount.c
// Use:   ALLOC_COUNT_OUT=out.txt LD_PRELOAD=$PWD/alloccount.so <program> ...
#define _GNU_SOURCE
#include <errno.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void __libc_free(void *);
extern void *__libc_memalign(size_t, size_t);

static atomic_ulong n_malloc, n_calloc, n_realloc, n_free, n_aligned, bytes;

void *malloc(size_t size) {
    atomic_fetch_add_explicit(&n_malloc, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, size, memory_order_relaxed);
    return __libc_malloc(size);
}

void *calloc(size_t count, size_t size) {
    atomic_fetch_add_explicit(&n_calloc, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, count * size, memory_order_relaxed);
    return __libc_calloc(count, size);
}

void *realloc(void *pointer, size_t size) {
    atomic_fetch_add_explicit(&n_realloc, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, size, memory_order_relaxed);
    return __libc_realloc(pointer, size);
}

void free(void *pointer) {
    if (pointer != NULL) {
        atomic_fetch_add_explicit(&n_free, 1, memory_order_relaxed);
    }
    __libc_free(pointer);
}

int posix_memalign(void **out, size_t alignment, size_t size) {
    atomic_fetch_add_explicit(&n_aligned, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, size, memory_order_relaxed);
    void *pointer = __libc_memalign(alignment, size);
    if (pointer == NULL) {
        return ENOMEM;
    }
    *out = pointer;
    return 0;
}

void *aligned_alloc(size_t alignment, size_t size) {
    atomic_fetch_add_explicit(&n_aligned, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, size, memory_order_relaxed);
    return __libc_memalign(alignment, size);
}

void *memalign(size_t alignment, size_t size) {
    atomic_fetch_add_explicit(&n_aligned, 1, memory_order_relaxed);
    atomic_fetch_add_explicit(&bytes, size, memory_order_relaxed);
    return __libc_memalign(alignment, size);
}

__attribute__((destructor)) static void report(void) {
    char line[256];
    int length = snprintf(line, sizeof line, "malloc=%lu calloc=%lu realloc=%lu aligned=%lu free=%lu bytes=%lu\n",
                          atomic_load(&n_malloc), atomic_load(&n_calloc), atomic_load(&n_realloc),
                          atomic_load(&n_aligned), atomic_load(&n_free), atomic_load(&bytes));
    const char *path = getenv("ALLOC_COUNT_OUT");
    FILE *out = path != NULL ? fopen(path, "a") : NULL;
    if (out != NULL) {
        fwrite(line, 1, (size_t)length, out);
        fclose(out);
    } else {
        ssize_t ignored = write(2, line, (size_t)length);
        (void)ignored;
    }
}
