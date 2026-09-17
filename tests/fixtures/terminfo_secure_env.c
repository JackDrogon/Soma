#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <unistd.h>

typedef unsigned long (*getauxval_fn)(unsigned long);

static void
trace_observation(const char *message)
{
	const char	*path;
	ssize_t	 ignored;
	int		 fd;

	path = getenv("SOMA_AT_SECURE_TRACE");
	if (path == NULL)
		return;
	fd = open(path, O_WRONLY|O_CREAT|O_APPEND|O_CLOEXEC, 0600);
	if (fd == -1)
		return;
	ignored = write(fd, message, strlen(message));
	(void)ignored;
	(void)close(fd);
}

__attribute__((constructor)) static void
mark_shim_loaded(void)
{
	(void)setenv("SOMA_AT_SECURE_SHIM", "1", 1);
	trace_observation("loaded\n");
}

unsigned long
getauxval(unsigned long type)
{
	union {
		void *object;
		getauxval_fn function;
	} next;

	if (type == AT_SECURE) {
		trace_observation("getauxval(AT_SECURE)=1\n");
		return (1);
	}

	next.object = dlsym(RTLD_NEXT, "getauxval");
	if (next.object == NULL) {
		errno = ENOENT;
		return (0);
	}
	return (next.function(type));
}
