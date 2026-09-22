#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <stddef.h>

/*
 * Refuses exactly one reservation so the print path's allocation failure can be
 * reached without exhausting the process. The size is an unusual odd byte count
 * chosen by the test, so no unrelated allocation matches it.
 */

static void *(*real_malloc)(size_t);

static void
resolve_malloc(void)
{
	if (real_malloc == NULL)
		real_malloc = dlsym(RTLD_NEXT, "malloc");
}

__attribute__((constructor)) static void
resolve_malloc_early(void)
{
	resolve_malloc();
}

void *
malloc(size_t size)
{
	resolve_malloc();
	if (size == PRINT_ALLOCATION_FAILURE_SIZE) {
		errno = ENOMEM;
		return NULL;
	}
	return real_malloc(size);
}
