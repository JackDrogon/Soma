#define _GNU_SOURCE 1

#include <glob.h>
#include <grp.h>
#include <netinet/in.h>
#include <poll.h>
#include <pwd.h>
#include <regex.h>
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <sys/utsname.h>
#include <termios.h>
#include <time.h>

#define TYPE_HEADER(name, type)                                                \
    printf(name " %zu %zu", sizeof(type), _Alignof(type))
#define FIELD(type, field) printf(" %zu", offsetof(type, field))
#define TYPE_END() putchar('\n')

int
main(void)
{
    TYPE_HEADER("timeval", struct timeval);
    FIELD(struct timeval, tv_sec);
    FIELD(struct timeval, tv_usec);
    TYPE_END();

    TYPE_HEADER("timespec", struct timespec);
    FIELD(struct timespec, tv_sec);
    FIELD(struct timespec, tv_nsec);
    TYPE_END();

    TYPE_HEADER("tm", struct tm);
    FIELD(struct tm, tm_sec);
    FIELD(struct tm, tm_min);
    FIELD(struct tm, tm_hour);
    FIELD(struct tm, tm_mday);
    FIELD(struct tm, tm_mon);
    FIELD(struct tm, tm_year);
    FIELD(struct tm, tm_wday);
    FIELD(struct tm, tm_yday);
    FIELD(struct tm, tm_isdst);
    FIELD(struct tm, tm_gmtoff);
    FIELD(struct tm, tm_zone);
    TYPE_END();

    TYPE_HEADER("termios", struct termios);
    FIELD(struct termios, c_iflag);
    FIELD(struct termios, c_oflag);
    FIELD(struct termios, c_cflag);
    FIELD(struct termios, c_lflag);
    FIELD(struct termios, c_line);
    FIELD(struct termios, c_cc);
    FIELD(struct termios, c_ispeed);
    FIELD(struct termios, c_ospeed);
    TYPE_END();

    TYPE_HEADER("winsize", struct winsize);
    FIELD(struct winsize, ws_row);
    FIELD(struct winsize, ws_col);
    FIELD(struct winsize, ws_xpixel);
    FIELD(struct winsize, ws_ypixel);
    TYPE_END();

    TYPE_HEADER("stat", struct stat);
    FIELD(struct stat, st_dev);
    FIELD(struct stat, st_ino);
    FIELD(struct stat, st_nlink);
    FIELD(struct stat, st_mode);
    FIELD(struct stat, st_uid);
    FIELD(struct stat, st_gid);
    FIELD(struct stat, st_rdev);
    FIELD(struct stat, st_size);
    FIELD(struct stat, st_blksize);
    FIELD(struct stat, st_blocks);
    FIELD(struct stat, st_atim);
    FIELD(struct stat, st_mtim);
    FIELD(struct stat, st_ctim);
    TYPE_END();

    TYPE_HEADER("passwd", struct passwd);
    FIELD(struct passwd, pw_name);
    FIELD(struct passwd, pw_passwd);
    FIELD(struct passwd, pw_uid);
    FIELD(struct passwd, pw_gid);
    FIELD(struct passwd, pw_gecos);
    FIELD(struct passwd, pw_dir);
    FIELD(struct passwd, pw_shell);
    TYPE_END();

    TYPE_HEADER("group", struct group);
    FIELD(struct group, gr_name);
    FIELD(struct group, gr_passwd);
    FIELD(struct group, gr_gid);
    FIELD(struct group, gr_mem);
    TYPE_END();

    TYPE_HEADER("pollfd", struct pollfd);
    FIELD(struct pollfd, fd);
    FIELD(struct pollfd, events);
    FIELD(struct pollfd, revents);
    TYPE_END();

    TYPE_HEADER("sigset_t", sigset_t);
    TYPE_END();

    TYPE_HEADER("sigaction", struct sigaction);
    FIELD(struct sigaction, sa_mask);
    FIELD(struct sigaction, sa_flags);
    FIELD(struct sigaction, sa_restorer);
    TYPE_END();

    TYPE_HEADER("siginfo_t", siginfo_t);
    FIELD(siginfo_t, si_signo);
    FIELD(siginfo_t, si_errno);
    FIELD(siginfo_t, si_code);
    TYPE_END();

    TYPE_HEADER("FILE", FILE);
    FIELD(FILE, _flags);
    FIELD(FILE, _IO_read_ptr);
    FIELD(FILE, _IO_write_ptr);
    FIELD(FILE, _chain);
    FIELD(FILE, _fileno);
    FIELD(FILE, _old_offset);
    FIELD(FILE, _lock);
    FIELD(FILE, _offset);
    FIELD(FILE, _mode);
    TYPE_END();

    TYPE_HEADER("regex_t", regex_t);
    FIELD(regex_t, buffer);
    FIELD(regex_t, allocated);
    FIELD(regex_t, used);
    FIELD(regex_t, syntax);
    FIELD(regex_t, fastmap);
    FIELD(regex_t, translate);
    FIELD(regex_t, re_nsub);
    TYPE_END();

    TYPE_HEADER("regmatch_t", regmatch_t);
    FIELD(regmatch_t, rm_so);
    FIELD(regmatch_t, rm_eo);
    TYPE_END();

    TYPE_HEADER("glob_t", glob_t);
    FIELD(glob_t, gl_pathc);
    FIELD(glob_t, gl_pathv);
    FIELD(glob_t, gl_offs);
    FIELD(glob_t, gl_flags);
    FIELD(glob_t, gl_closedir);
    FIELD(glob_t, gl_readdir);
    FIELD(glob_t, gl_opendir);
    FIELD(glob_t, gl_lstat);
    FIELD(glob_t, gl_stat);
    TYPE_END();

    TYPE_HEADER("cc_t", cc_t);
    TYPE_END();
    TYPE_HEADER("speed_t", speed_t);
    TYPE_END();
    TYPE_HEADER("tcflag_t", tcflag_t);
    TYPE_END();
    TYPE_HEADER("size_t", size_t);
    TYPE_END();
    TYPE_HEADER("intptr_t", intptr_t);
    printf(" %d", (intptr_t)-1 < 0);
    TYPE_END();
    printf("SIG_IGN %ld\n", (long)(intptr_t)SIG_IGN);
    int (*checked_fstat)(int, struct stat *) = fstat;
    unsigned int (*checked_major)(dev_t) = gnu_dev_major;
    unsigned int (*checked_minor)(dev_t) = gnu_dev_minor;
    (void)checked_fstat;
    (void)checked_major;
    (void)checked_minor;

    return ferror(stdout) ? 1 : 0;
}
