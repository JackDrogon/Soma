#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

struct checked_signal {
	int number;
	const char *name;
};

static const struct checked_signal checked_signals[] = {
	{ SIGPIPE, "SIGPIPE" },
	{ SIGTSTP, "SIGTSTP" },
	{ SIGTTIN, "SIGTTIN" },
	{ SIGTTOU, "SIGTTOU" },
	{ SIGQUIT, "SIGQUIT" },
	{ SIGINT, "SIGINT" },
	{ SIGHUP, "SIGHUP" },
	{ SIGCHLD, "SIGCHLD" },
	{ SIGCONT, "SIGCONT" },
	{ SIGTERM, "SIGTERM" },
	{ SIGUSR1, "SIGUSR1" },
	{ SIGUSR2, "SIGUSR2" },
	{ SIGWINCH, "SIGWINCH" },
	{ SIGALRM, "SIGALRM" },
};

static void
caught_signal(int signal_number)
{
	(void)signal_number;
}

static void
report_error(const char *stage, const char *detail)
{
	fprintf(stderr, "bootstrap-probe: stage=%s detail=%s error=%s\n", stage,
	    detail, strerror(errno));
}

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
write_signal_state(FILE *file, const sigset_t *mask,
	const struct checked_signal *checked)
{
	struct sigaction action;
	const char *disposition;
	int blocked;

	blocked = sigismember(mask, checked->number);
	if (blocked == -1 || sigaction(checked->number, NULL, &action) != 0)
		return (-1);
	if (action.sa_handler == SIG_DFL)
		disposition = "DFL";
	else if (action.sa_handler == SIG_IGN)
		disposition = "IGN";
	else
		disposition = "CAUGHT";
	if (fprintf(file, "MASK %s %d\nDISPOSITION %s %s\n", checked->name,
	    blocked, checked->name, disposition) < 0)
		return (-1);
	return (0);
}

static int
write_report(int argc, char **argv)
{
	const char *output = getenv("BOOTSTRAP_REPORT");
	char temporary[PATH_MAX];
	sigset_t mask;
	FILE *file;
	size_t i;
	int argument;

	if (output == NULL || *output == '\0') {
		errno = EINVAL;
		report_error("report-open", "BOOTSTRAP_REPORT is required");
		return (124);
	}
	if (snprintf(temporary, sizeof temporary, "%s.tmp.%ld", output,
	    (long)getpid()) >= (int)sizeof temporary) {
		errno = ENAMETOOLONG;
		report_error("report-open", "temporary path");
		return (124);
	}
	file = fopen(temporary, "wx");
	if (file == NULL) {
		report_error("report-open", temporary);
		return (124);
	}
	if (sigprocmask(SIG_SETMASK, NULL, &mask) != 0)
		goto fail;
	if (fprintf(file, "VERSION 1\nPID %ld\nPPID %ld\nARGC %d\n",
	    (long)getpid(), (long)getppid(), argc) < 0)
		goto fail;
	for (argument = 0; argument < argc; argument++) {
		if (fprintf(file, "ARGV %d ", argument) < 0 ||
		    write_hex(file, argv[argument]) != 0 || fputc('\n', file) == EOF)
			goto fail;
	}
	for (i = 0; i < sizeof checked_signals / sizeof checked_signals[0]; i++) {
		if (write_signal_state(file, &mask, &checked_signals[i]) != 0)
			goto fail;
	}
	if (write_environment(file, "BOOTSTRAP_CALLER_PID") != 0 ||
	    write_environment(file, "RAW_BOOT") != 0 ||
	    fprintf(file, "END\n") < 0 || fflush(file) != 0 ||
	    fsync(fileno(file)) != 0)
		goto fail;
	if (fclose(file) != 0)
		goto fail_closed;
	if (rename(temporary, output) != 0)
		goto fail_closed;
	return (0);

fail:
	report_error("report-write", temporary);
	fclose(file);
fail_closed:
	unlink(temporary);
	return (124);
}

static int
launch_tmux(int argc, char **argv)
{
	struct sigaction action;
	sigset_t mask;
	char caller_pid[32];
	char *tmux_argv[9];

	if (argc != 6) {
		fprintf(stderr,
		    "usage: bootstrap-probe --launch TMUX SOCKET REPORT COMMAND\n");
		return (125);
	}
	if (sigemptyset(&mask) != 0 || sigaddset(&mask, SIGALRM) != 0 ||
	    sigaddset(&mask, SIGUSR2) != 0 ||
	    sigprocmask(SIG_SETMASK, &mask, NULL) != 0) {
		report_error("launcher-signals", "signal mask");
		return (125);
	}
	memset(&action, 0, sizeof action);
	sigemptyset(&action.sa_mask);
	action.sa_handler = SIG_IGN;
	if (sigaction(SIGTTIN, &action, NULL) != 0 ||
	    sigaction(SIGTTOU, &action, NULL) != 0) {
		report_error("launcher-signals", "ignored dispositions");
		return (125);
	}
	action.sa_handler = caught_signal;
	if (sigaction(SIGALRM, &action, NULL) != 0 ||
	    sigaction(SIGUSR1, &action, NULL) != 0) {
		report_error("launcher-signals", "caught dispositions");
		return (125);
	}
	if (snprintf(caller_pid, sizeof caller_pid, "%ld", (long)getpid()) >=
	    (int)sizeof caller_pid || setenv("BOOTSTRAP_CALLER_PID", caller_pid, 1) != 0 ||
	    setenv("BOOTSTRAP_REPORT", argv[4], 1) != 0 ||
	    setenv("SHELL", argv[0], 1) != 0) {
		report_error("launcher-environment", "setenv");
		return (125);
	}
	tmux_argv[0] = argv[2];
	tmux_argv[1] = "-S";
	tmux_argv[2] = argv[3];
	tmux_argv[3] = "-f";
	tmux_argv[4] = "/dev/null";
	tmux_argv[5] = "-c";
	tmux_argv[6] = argv[5];
	tmux_argv[7] = NULL;
	execv(argv[2], tmux_argv);
	report_error("launcher-exec", argv[2]);
	return (125);
}

int
main(int argc, char **argv)
{
	if (argc > 1 && strcmp(argv[1], "--launch") == 0)
		return (launch_tmux(argc, argv));
	return (write_report(argc, argv));
}
