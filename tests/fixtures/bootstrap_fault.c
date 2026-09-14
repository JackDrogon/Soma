#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int
fault_enabled(const char *name)
{
	const char *selected = getenv("BOOTSTRAP_FAULT");

	return (selected != NULL && strcmp(selected, name) == 0);
}

static void
record_fault(const char *name)
{
	const char *path = getenv("BOOTSTRAP_FAULT_LOG");
	int fd;

	if (path == NULL || *path == '\0')
		return;
	fd = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0600);
	if (fd == -1)
		return;
	if (write(fd, name, strlen(name)) != (ssize_t)strlen(name) ||
	    write(fd, "\n", 1) != 1) {
		(void)close(fd);
		return;
	}
	(void)close(fd);
}

int
daemon(int nochdir, int noclose)
{
	typedef int (*daemon_function)(int, int);
	union {
		void *object;
		daemon_function function;
	} resolved;

	if (fault_enabled("daemon")) {
		record_fault("daemon");
		errno = EIO;
		return (-1);
	}
	resolved.object = dlsym(RTLD_NEXT, "daemon");
	if (resolved.object == NULL) {
		errno = ENOSYS;
		return (-1);
	}
	return (resolved.function(nochdir, noclose));
}

int
execl(const char *path, const char *arg, ...)
{
	char *arguments[65];
	va_list values;
	size_t count = 0;
	const char *value = arg;

	if (fault_enabled("execl")) {
		record_fault("execl");
		errno = EIO;
		return (-1);
	}
	va_start(values, arg);
	while (value != NULL && count < 64) {
		arguments[count++] = (char *)value;
		value = va_arg(values, const char *);
	}
	va_end(values);
	if (value != NULL) {
		errno = E2BIG;
		return (-1);
	}
	arguments[count] = NULL;
	return (execv(path, arguments));
}
