#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <stddef.h>

static int (*real_posix_memalign)(void **, size_t, size_t);

__attribute__((constructor)) static void
resolve_posix_memalign(void)
{
	real_posix_memalign = dlsym(RTLD_NEXT, "posix_memalign");
}

int
posix_memalign(void **memptr, size_t alignment, size_t size)
{
	if (alignment != 64 || size != INPUT_CTX_SIZE)
		return real_posix_memalign(memptr, alignment, size);
	errno = EINVAL;
	return ENOMEM;
}
