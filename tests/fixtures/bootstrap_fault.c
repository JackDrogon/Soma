#define _GNU_SOURCE

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int
fault_enabled(const char *name)
{
	const char *selected = getenv("BOOTSTRAP_FAULT");

	return (selected != NULL && strcmp(selected, name) == 0);
}

static int
fault_timing_is(const char *timing)
{
	const char *selected = getenv("BOOTSTRAP_FAULT_TIMING");

	return (selected != NULL && strcmp(selected, timing) == 0);
}

static void
wait_for_fault_sync(void)
{
	const char *path = getenv("BOOTSTRAP_FAULT_SYNC");
	char byte;
	int fd;

	if (path == NULL || *path == '\0')
		return;
	do
		fd = open(path, O_RDONLY);
	while (fd == -1 && errno == EINTR);
	if (fd == -1)
		return;
	while (read(fd, &byte, 1) == -1 && errno == EINTR)
		/* nothing */;
	(void)close(fd);
}

static void
signal_fault_sync(void)
{
	const char *path = getenv("BOOTSTRAP_FAULT_SYNC");
	int fd, saved_errno = errno;

	if (path == NULL || *path == '\0')
		return;
	do
		fd = open(path, O_WRONLY);
	while (fd == -1 && errno == EINTR);
	if (fd != -1) {
		while (write(fd, "x", 1) == -1 && errno == EINTR)
			/* nothing */;
		(void)close(fd);
	}
	errno = saved_errno;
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
		if (fault_timing_is("after-write"))
			wait_for_fault_sync();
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

ssize_t
sendmsg(int socket, const struct msghdr *message, int flags)
{
	typedef ssize_t (*sendmsg_function)(int, const struct msghdr *, int);
	static int waited_for_daemon_eof;
	struct pollfd event = { .fd = socket, .events = POLLIN | POLLHUP };
	union {
		void *object;
		sendmsg_function function;
	} resolved;
	ssize_t result;

	resolved.object = dlsym(RTLD_NEXT, "sendmsg");
	if (resolved.object == NULL) {
		errno = ENOSYS;
		return (-1);
	}
	if (fault_enabled("daemon") && fault_timing_is("before-write") &&
	    !waited_for_daemon_eof) {
		waited_for_daemon_eof = 1;
		do
			result = poll(&event, 1, -1);
		while (result == -1 && errno == EINTR);
		if (result == -1)
			return (-1);
	}
	result = resolved.function(socket, message, flags);
	if (fault_enabled("daemon") && fault_timing_is("after-write") &&
	    !waited_for_daemon_eof) {
		waited_for_daemon_eof = 1;
		signal_fault_sync();
	}
	return (result);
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

/*
 * The same fault point for Soma: its client execs the shell with an explicit
 * environment through execve, where the fixed C client calls execl. glibc's
 * own exec wrappers (the probe's execv) reach execve internally and are not
 * interposed here.
 */
int
execve(const char *path, char *const argv[], char *const envp[])
{
	typedef int (*execve_function)(const char *, char *const[],
	    char *const[]);
	union {
		void *object;
		execve_function function;
	} resolved;

	if (fault_enabled("execl")) {
		record_fault("execl");
		errno = EIO;
		return (-1);
	}
	resolved.object = dlsym(RTLD_NEXT, "execve");
	if (resolved.object == NULL) {
		errno = ENOSYS;
		return (-1);
	}
	return (resolved.function(path, argv, envp));
}
