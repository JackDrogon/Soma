#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <stdlib.h>
#include <stddef.h>

/*
 * Refuses exactly one reservation so a control allocation site can be failed
 * after its setup allocations have already succeeded. The size comes from the
 * child, and nothing is refused until the child arms the interposer; that keeps
 * log setup, state construction and the line buffer from matching by accident.
 */

static void *(*real_malloc)(size_t);
static void *(*real_realloc)(void *, size_t);
static void *(*real_calloc)(size_t, size_t);
static int (*real_posix_memalign)(void **, size_t, size_t);

static int failed;

static void
resolve(void)
{
	if (real_malloc == NULL)
		real_malloc = dlsym(RTLD_NEXT, "malloc");
	if (real_realloc == NULL)
		real_realloc = dlsym(RTLD_NEXT, "realloc");
	if (real_calloc == NULL)
		real_calloc = dlsym(RTLD_NEXT, "calloc");
	if (real_posix_memalign == NULL)
		real_posix_memalign = dlsym(RTLD_NEXT, "posix_memalign");
}

__attribute__((constructor)) static void
resolve_early(void)
{
	resolve();
}

static int
should_fail(size_t size)
{
	const char *armed;
	const char *want;
	char *end;
	unsigned long parsed;

	if (failed)
		return 0;
	armed = getenv("SOMA_CONTROL_ALLOC_ARMED");
	if (armed == NULL || armed[0] != '1')
		return 0;
	want = getenv("SOMA_CONTROL_ALLOC_FAIL_SIZE");
	if (want == NULL || want[0] == '\0')
		return 0;
	parsed = strtoul(want, &end, 10);
	if (end == want || *end != '\0')
		return 0;
	if (size != (size_t)parsed)
		return 0;
	failed = 1;
	errno = ENOMEM;
	return 1;
}

void *
malloc(size_t size)
{
	resolve();
	if (should_fail(size))
		return NULL;
	return real_malloc(size);
}

void *
realloc(void *ptr, size_t size)
{
	resolve();
	if (should_fail(size))
		return NULL;
	return real_realloc(ptr, size);
}

void *
calloc(size_t nmemb, size_t size)
{
	resolve();
	if (size != 0 && nmemb > (size_t)-1 / size)
		return real_calloc(nmemb, size);
	if (should_fail(nmemb * size))
		return NULL;
	return real_calloc(nmemb, size);
}

int
posix_memalign(void **memptr, size_t alignment, size_t size)
{
	resolve();
	if (should_fail(size))
		return ENOMEM;
	return real_posix_memalign(memptr, alignment, size);
}
