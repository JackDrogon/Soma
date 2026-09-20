#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/types.h>
#include <termios.h>
#include <unistd.h>

static int
write_hex(FILE *file, const char *value)
{
	const unsigned char *byte = (const unsigned char *)value;

	while (*byte != '\0') {
		if (fprintf(file, "%02x", *byte++) < 0)
			return (-1);
	}
	return (0);
}

static int
write_value(FILE *file, const char *prefix, const char *value)
{
	if (fprintf(file, "%s ", prefix) < 0 || write_hex(file, value) != 0 ||
	    fputc('\n', file) == EOF)
		return (-1);
	return (0);
}

static int
write_environment(FILE *file, const char *name)
{
	const char *value = getenv(name);

	if (value == NULL)
		return (fprintf(file, "ENV %s UNSET\n", name) < 0 ? -1 : 0);
	if (fprintf(file, "ENV %s SET ", name) < 0 || write_hex(file, value) != 0 ||
	    fputc('\n', file) == EOF)
		return (-1);
	return (0);
}

static int
write_tty(FILE *file, int fd)
{
	char name[PATH_MAX];
	int is_tty = isatty(fd);

	if (!is_tty)
		return (fprintf(file, "TTY %d 0 -\n", fd) < 0 ? -1 : 0);
	if (ttyname_r(fd, name, sizeof name) != 0)
		return (-1);
	if (fprintf(file, "TTY %d 1 ", fd) < 0 || write_hex(file, name) != 0 ||
	    fputc('\n', file) == EOF)
		return (-1);
	return (0);
}

static int
requested_exit_status(void)
{
	const char *value = getenv("PROBE_EXIT");
	char *end;
	long status;

	if (value == NULL)
		return (0);
	errno = 0;
	status = strtol(value, &end, 10);
	if (errno != 0 || *value == '\0' || *end != '\0' || status < 0 || status > 255)
		return (125);
	return ((int)status);
}

int
main(int argc, char **argv)
{
	static const char *environment[] = {
		"PATH", "PWD", "SHELL", "RAW_ENV", "VISIBLE", "HIDDEN", "UNSET_ME",
		"EXEC_SOURCE"
	};
	const char *output = getenv("PROBE_OUTPUT");
	char temporary[PATH_MAX], cwd[PATH_MAX];
	struct winsize size;
	FILE *file;
	pid_t foreground = -1;
	int fd, i, status = requested_exit_status();

	if (output == NULL || *output == '\0') {
		fprintf(stderr, "process-exec-probe: PROBE_OUTPUT is required\n");
		return (124);
	}
	if (snprintf(temporary, sizeof temporary, "%s.tmp.%ld", output,
	    (long)getpid()) >= (int)sizeof temporary) {
		fprintf(stderr, "process-exec-probe: output path is too long\n");
		return (124);
	}
	file = fopen(temporary, "wx");
	if (file == NULL) {
		fprintf(stderr, "process-exec-probe: fopen %s: %s\n", temporary,
		    strerror(errno));
		return (124);
	}

	if (fprintf(file, "VERSION 1\nPID %ld\nARGC %d\n", (long)getpid(), argc) < 0)
		goto fail;
	for (i = 0; i < argc; i++) {
		if (fprintf(file, "ARGV %d ", i) < 0 || write_hex(file, argv[i]) != 0 ||
		    fputc('\n', file) == EOF)
			goto fail;
	}
	for (i = 0; i < (int)(sizeof environment / sizeof environment[0]); i++) {
		if (write_environment(file, environment[i]) != 0)
			goto fail;
	}
	if (getcwd(cwd, sizeof cwd) == NULL || write_value(file, "CWD", cwd) != 0)
		goto fail;
	for (fd = STDIN_FILENO; fd <= STDERR_FILENO; fd++) {
		if (write_tty(file, fd) != 0)
			goto fail;
	}
	if (isatty(STDIN_FILENO))
		foreground = tcgetpgrp(STDIN_FILENO);
	memset(&size, 0, sizeof size);
	if (isatty(STDIN_FILENO) && ioctl(STDIN_FILENO, TIOCGWINSZ, &size) != 0)
		goto fail;
	if (fprintf(file,
	    "PGRP %ld\nSID %ld\nFGPGRP %ld\nWINSIZE %u %u\nEXIT %d\nEND\n",
	    (long)getpgrp(), (long)getsid(0), (long)foreground,
	    (unsigned)size.ws_row, (unsigned)size.ws_col, status) < 0)
		goto fail;
	if (fflush(file) != 0)
		goto fail;
	if (fsync(fileno(file)) != 0)
		goto fail;
	if (fclose(file) != 0)
		goto fail_closed;
	if (rename(temporary, output) != 0)
		goto fail_closed;
	return (status);

fail:
	fprintf(stderr, "process-exec-probe: report write failed: %s\n",
	    strerror(errno));
	fclose(file);
fail_closed:
	unlink(temporary);
	return (124);
}
