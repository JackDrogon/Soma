#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <signal.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#include <event2/event.h>
#include <event2/event_compat.h>
#include <event2/event_struct.h>
#include <event2/util.h>

_Static_assert(LIBEVENT_VERSION_NUMBER == 0x02010d00,
    "reactor_contract.c requires libevent 2.1.13 headers");

static const char *current_case = "startup";

static int observe_next_realloc;
static size_t observed_realloc_size;
static int fail_next_realloc;
static unsigned allocator_failure_fired;
static size_t allocator_failure_size;

static void *
probe_malloc(size_t size)
{
    return malloc(size);
}

static void *
probe_realloc(void *pointer, size_t size)
{
    if (observe_next_realloc) {
        observed_realloc_size = size;
        observe_next_realloc = 0;
    }
    if (fail_next_realloc) {
        fail_next_realloc = 0;
        allocator_failure_fired++;
        allocator_failure_size = size;
        errno = ENOMEM;
        return NULL;
    }
    return realloc(pointer, size);
}

static void
probe_free(void *pointer)
{
    free(pointer);
}

static void
tracef(const char *stage, const char *format, ...)
{
    va_list ap;

    printf("case=%s stage=%s ", current_case, stage);
    va_start(ap, format);
    vprintf(format, ap);
    va_end(ap);
    putchar('\n');
    fflush(stdout);
}

static void
failf(const char *stage, const char *format, ...)
{
    int saved_errno = errno;
    va_list ap;

    fprintf(stderr, "FAIL case=%s stage=%s errno=%d (%s): ", current_case,
        stage, saved_errno, strerror(saved_errno));
    va_start(ap, format);
    vfprintf(stderr, format, ap);
    va_end(ap);
    fputc('\n', stderr);
}

#define REQUIRE(condition, stage, ...) do { \
    if (!(condition)) { \
        failf((stage), __VA_ARGS__); \
        result = 1; \
        goto cleanup; \
    } \
} while (0)

static struct event_base *
new_fixed_base(void)
{
    struct event_base *base;
    int saved_errno;

    if (setenv("EVENT_NOEPOLL", "1", 1) != 0) {
        failf("base", "setenv EVENT_NOEPOLL failed");
        return NULL;
    }
    base = event_init();
    saved_errno = errno;
    if (unsetenv("EVENT_NOEPOLL") != 0 && base != NULL) {
        event_base_free(base);
        failf("base", "unsetenv EVENT_NOEPOLL failed");
        return NULL;
    }
    errno = saved_errno;
    if (base == NULL) {
        failf("base", "event_init returned NULL");
        return NULL;
    }
    tracef("base", "method=%s", event_get_method());
    return base;
}

static int
make_socketpair(int sockets[2])
{
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sockets) != 0)
        return -1;
    if (evutil_make_socket_nonblocking(sockets[0]) != 0 ||
        evutil_make_socket_nonblocking(sockets[1]) != 0) {
        close(sockets[0]);
        close(sockets[1]);
        sockets[0] = -1;
        sockets[1] = -1;
        return -1;
    }
    return 0;
}

static void
close_socketpair(int sockets[2])
{
    if (sockets[0] != -1) {
        close(sockets[0]);
        sockets[0] = -1;
    }
    if (sockets[1] != -1) {
        close(sockets[1]);
        sockets[1] = -1;
    }
}

static int
write_one(int fd)
{
    const unsigned char byte = 0x5a;
    ssize_t n;

    do {
        n = write(fd, &byte, sizeof byte);
    } while (n < 0 && errno == EINTR);
    return n == (ssize_t)sizeof byte ? 0 : -1;
}

static int
read_one(int fd)
{
    unsigned char byte;
    ssize_t n;

    do {
        n = recv(fd, &byte, sizeof byte, 0);
    } while (n < 0 && errno == EINTR);
    return n == (ssize_t)sizeof byte ? 0 : -1;
}

struct sequence_state {
    const char *phase;
    char sequence[32];
    size_t length;
    unsigned calls[4];
    int callback_error;
};

static void
sequence_reset(struct sequence_state *state, const char *phase)
{
    state->phase = phase;
    state->length = 0;
    state->sequence[0] = '\0';
}

static void
sequence_add(struct sequence_state *state, char marker)
{
    if (state->length + 1 >= sizeof state->sequence) {
        state->callback_error = 1;
        return;
    }
    state->sequence[state->length++] = marker;
    state->sequence[state->length] = '\0';
}

struct watcher_argument {
    struct sequence_state *state;
    const char *name;
    char marker;
    unsigned index;
};

static void
watcher_callback(evutil_socket_t fd, short what, void *argument)
{
    struct watcher_argument *watcher = argument;
    struct sequence_state *state = watcher->state;

    (void)fd;
    state->calls[watcher->index]++;
    sequence_add(state, watcher->marker);
    tracef("watcher-callback",
        "phase=%s name=%s call=%u read=%d write=%d timeout=%d signal=%d",
        state->phase, watcher->name, state->calls[watcher->index],
        (what & EV_READ) != 0, (what & EV_WRITE) != 0,
        (what & EV_TIMEOUT) != 0, (what & EV_SIGNAL) != 0);
}

static int
dispatch_same_fd_phase(struct sequence_state *state, int sockets[2])
{
    int loop_result;

    if (write_one(sockets[1]) != 0)
        return -1;
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    if (read_one(sockets[0]) != 0)
        return -1;
    tracef("watcher-phase-after",
        "phase=%s loop_result=%d sequence=%s calls_a=%u calls_b=%u calls_c=%u",
        state->phase, loop_result, state->sequence, state->calls[0],
        state->calls[1], state->calls[2]);
    return loop_result < 0 ? -1 : 0;
}

static int
probe_same_fd_watchers(void)
{
    struct event_base *base = NULL;
    struct event watchers[3];
    struct sequence_state state = {0};
    struct watcher_argument arguments[3] = {
        { &state, "A", 'A', 0 },
        { &state, "B", 'B', 1 },
        { &state, "C", 'C', 2 },
    };
    int sockets[2] = {-1, -1};
    int readd_result;
    int delete_result;
    int add_result;
    int result = 0;
    unsigned i;

    memset(watchers, 0, sizeof watchers);
    base = new_fixed_base();
    REQUIRE(base != NULL, "same-fd", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "same-fd",
        "socketpair setup failed");
    for (i = 0; i < 3; i++)
        event_set(&watchers[i], sockets[0], EV_READ | EV_PERSIST,
            watcher_callback, &arguments[i]);

    REQUIRE(event_add(&watchers[0], NULL) == 0, "add-two",
        "adding watcher A failed");
    REQUIRE(event_add(&watchers[1], NULL) == 0, "add-two",
        "adding watcher B failed");
    sequence_reset(&state, "add-two");
    tracef("watcher-queued", "phase=%s pending_a=%d pending_b=%d",
        state.phase, event_pending(&watchers[0], EV_READ, NULL),
        event_pending(&watchers[1], EV_READ, NULL));
    REQUIRE(dispatch_same_fd_phase(&state, sockets) == 0, "add-two",
        "dispatch failed");

    REQUIRE(event_add(&watchers[2], NULL) == 0, "add-three",
        "adding watcher C failed");
    sequence_reset(&state, "add-three");
    REQUIRE(dispatch_same_fd_phase(&state, sockets) == 0, "add-three",
        "dispatch failed");

    readd_result = event_add(&watchers[1], NULL);
    REQUIRE(readd_result == 0, "pending-readd", "re-adding watcher B failed");
    sequence_reset(&state, "pending-readd");
    tracef("watcher-readd", "result=%d pending_b=%d", readd_result,
        event_pending(&watchers[1], EV_READ, NULL));
    REQUIRE(dispatch_same_fd_phase(&state, sockets) == 0, "pending-readd",
        "dispatch failed");

    delete_result = event_del(&watchers[1]);
    add_result = event_add(&watchers[1], NULL);
    REQUIRE(delete_result == 0 && add_result == 0, "delete-add",
        "delete/add watcher B failed");
    sequence_reset(&state, "delete-add");
    tracef("watcher-delete-add", "delete_result=%d add_result=%d",
        delete_result, add_result);
    REQUIRE(dispatch_same_fd_phase(&state, sockets) == 0, "delete-add",
        "dispatch failed");
    REQUIRE(state.callback_error == 0, "same-fd", "sequence overflow");

cleanup:
    for (i = 0; i < 3; i++) {
        if (event_initialized(&watchers[i]))
            (void)event_del(&watchers[i]);
    }
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_read_write_interests(void)
{
    struct event_base *base = NULL;
    struct event read_event = {0};
    struct event write_event = {0};
    struct event both_event = {0};
    struct sequence_state state = {0};
    struct watcher_argument read_argument = { &state, "read", 'R', 0 };
    struct watcher_argument write_argument = { &state, "write", 'W', 1 };
    struct watcher_argument both_argument = { &state, "both", 'B', 2 };
    int sockets[2] = {-1, -1};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "read-write", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "read-write",
        "socketpair setup failed");
    event_set(&read_event, sockets[0], EV_READ | EV_PERSIST,
        watcher_callback, &read_argument);
    event_set(&write_event, sockets[0], EV_WRITE | EV_PERSIST,
        watcher_callback, &write_argument);
    event_set(&both_event, sockets[0], EV_READ | EV_WRITE | EV_PERSIST,
        watcher_callback, &both_argument);
    REQUIRE(event_add(&read_event, NULL) == 0, "read-write",
        "adding read watcher failed");
    REQUIRE(event_add(&write_event, NULL) == 0, "read-write",
        "adding write watcher failed");
    REQUIRE(event_add(&both_event, NULL) == 0, "read-write",
        "adding combined watcher failed");
    REQUIRE(write_one(sockets[1]) == 0, "read-write", "peer write failed");

    sequence_reset(&state, "simultaneous");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "read-write", "event loop failed");
    REQUIRE(read_one(sockets[0]) == 0, "read-write", "peer byte drain failed");
    tracef("read-write-after",
        "loop_result=%d sequence=%s read_calls=%u write_calls=%u both_calls=%u",
        loop_result, state.sequence, state.calls[0], state.calls[1],
        state.calls[2]);
    REQUIRE(state.callback_error == 0, "read-write", "sequence overflow");

cleanup:
    if (event_initialized(&read_event))
        (void)event_del(&read_event);
    if (event_initialized(&write_event))
        (void)event_del(&write_event);
    if (event_initialized(&both_event))
        (void)event_del(&both_event);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct delete_argument {
    struct sequence_state *state;
    struct event *victim;
    int delete_result;
};

static void
delete_ready_callback(evutil_socket_t fd, short what, void *argument)
{
    struct delete_argument *killer = argument;

    (void)fd;
    (void)what;
    killer->state->calls[0]++;
    sequence_add(killer->state, 'K');
    killer->delete_result = event_del(killer->victim);
    tracef("delete-ready-callback", "call=%u delete_result=%d",
        killer->state->calls[0], killer->delete_result);
}

static int
probe_manual_ready(void)
{
    struct event_base *base = NULL;
    struct event manual = {0};
    struct event ready = {0};
    struct event killer_event = {0};
    struct event victim = {0};
    struct sequence_state state = {0};
    struct watcher_argument manual_argument = { &state, "manual", 'M', 0 };
    struct watcher_argument ready_argument = { &state, "ready", 'F', 1 };
    struct watcher_argument victim_argument = { &state, "victim", 'V', 1 };
    struct delete_argument killer = { &state, &victim, -99 };
    int sockets[2] = {-1, -1};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "manual-ready", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "manual-ready",
        "socketpair setup failed");
    event_set(&manual, -1, 0, watcher_callback, &manual_argument);
    event_set(&ready, sockets[0], EV_READ | EV_PERSIST, watcher_callback,
        &ready_argument);
    REQUIRE(event_add(&ready, NULL) == 0, "manual-ready",
        "adding ready watcher failed");
    REQUIRE(write_one(sockets[1]) == 0, "manual-ready", "peer write failed");
    sequence_reset(&state, "manual-plus-ready");
    event_active(&manual, EV_TIMEOUT, 1);
    tracef("manual-ready-before", "sequence=%s manual_calls=%u ready_calls=%u",
        state.sequence, state.calls[0], state.calls[1]);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "manual-ready", "event loop failed");
    REQUIRE(read_one(sockets[0]) == 0, "manual-ready", "peer byte drain failed");
    tracef("manual-ready-after",
        "loop_result=%d sequence=%s manual_calls=%u ready_calls=%u",
        loop_result, state.sequence, state.calls[0], state.calls[1]);
    REQUIRE(event_del(&ready) == 0, "manual-ready", "ready delete failed");

    memset(state.calls, 0, sizeof state.calls);
    event_set(&killer_event, -1, 0, delete_ready_callback, &killer);
    event_set(&victim, sockets[0], EV_READ | EV_PERSIST, watcher_callback,
        &victim_argument);
    REQUIRE(event_add(&victim, NULL) == 0, "delete-ready",
        "adding victim watcher failed");
    REQUIRE(write_one(sockets[1]) == 0, "delete-ready", "peer write failed");
    sequence_reset(&state, "delete-queued-ready");
    event_active(&killer_event, EV_TIMEOUT, 1);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "delete-ready", "event loop failed");
    REQUIRE(read_one(sockets[0]) == 0, "delete-ready",
        "peer byte drain failed");
    tracef("delete-ready-after",
        "loop_result=%d sequence=%s killer_calls=%u victim_calls=%u delete_result=%d pending_victim=%d",
        loop_result, state.sequence, state.calls[0], state.calls[1],
        killer.delete_result, event_pending(&victim, EV_READ, NULL));
    REQUIRE(state.callback_error == 0, "manual-ready", "sequence overflow");

cleanup:
    if (event_initialized(&manual))
        (void)event_del(&manual);
    if (event_initialized(&ready))
        (void)event_del(&ready);
    if (event_initialized(&killer_event))
        (void)event_del(&killer_event);
    if (event_initialized(&victim))
        (void)event_del(&victim);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_repeated_active(void)
{
    struct event_base *base = NULL;
    struct event normal = {0};
    struct event normal_marker = {0};
    struct event signal_event = {0};
    struct event signal_marker = {0};
    struct sequence_state state = {0};
    struct watcher_argument normal_argument = { &state, "normal", 'N', 0 };
    struct watcher_argument normal_marker_argument = {
        &state, "normal-marker", 'M', 1
    };
    struct watcher_argument signal_argument = { &state, "signal", 'S', 0 };
    struct watcher_argument signal_marker_argument = {
        &state, "signal-marker", 'M', 1
    };
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "repeated-active", "could not create event base");
    event_set(&normal, -1, 0, watcher_callback, &normal_argument);
    event_set(&normal_marker, -1, 0, watcher_callback,
        &normal_marker_argument);
    sequence_reset(&state, "normal-repeat");
    event_active(&normal, EV_READ, 1);
    event_active(&normal_marker, EV_TIMEOUT, 1);
    event_active(&normal, EV_WRITE, 7);
    event_active(&normal, EV_TIMEOUT, 2);
    tracef("repeated-active-before", "phase=%s pending_mask=%d sequence=%s",
        state.phase,
        event_pending(&normal, EV_READ | EV_WRITE | EV_TIMEOUT, NULL),
        state.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "normal-repeat", "event loop failed");
    tracef("repeated-active-after",
        "phase=%s loop_result=%d sequence=%s primary_calls=%u marker_calls=%u",
        state.phase, loop_result, state.sequence, state.calls[0],
        state.calls[1]);

    memset(state.calls, 0, sizeof state.calls);
    event_set(&signal_event, SIGUSR2, EV_SIGNAL | EV_PERSIST,
        watcher_callback, &signal_argument);
    event_set(&signal_marker, -1, 0, watcher_callback,
        &signal_marker_argument);
    sequence_reset(&state, "signal-repeat");
    event_active(&signal_event, EV_SIGNAL, 3);
    event_active(&signal_marker, EV_TIMEOUT, 1);
    event_active(&signal_event, EV_READ, 1);
    tracef("repeated-active-before", "phase=%s pending_mask=%d sequence=%s",
        state.phase, event_pending(&signal_event, EV_SIGNAL | EV_READ, NULL),
        state.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "signal-repeat", "event loop failed");
    tracef("repeated-active-after",
        "phase=%s loop_result=%d sequence=%s primary_calls=%u marker_calls=%u",
        state.phase, loop_result, state.sequence, state.calls[0],
        state.calls[1]);
    REQUIRE(state.callback_error == 0, "repeated-active",
        "sequence overflow");

cleanup:
    if (event_initialized(&normal))
        (void)event_del(&normal);
    if (event_initialized(&normal_marker))
        (void)event_del(&normal_marker);
    if (event_initialized(&signal_event))
        (void)event_del(&signal_event);
    if (event_initialized(&signal_marker))
        (void)event_del(&signal_marker);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct signal_cancel_state {
    struct event *event;
    unsigned calls;
    int delete_result;
};

static void
signal_cancel_callback(evutil_socket_t fd, short what, void *argument)
{
    struct signal_cancel_state *state = argument;

    state->calls++;
    state->delete_result = event_del(state->event);
    tracef("signal-cancel-callback",
        "call=%u fd_is_usr1=%d signal=%d delete_result=%d",
        state->calls, fd == SIGUSR1, (what & EV_SIGNAL) != 0,
        state->delete_result);
}

static int
probe_signal_cancel(void)
{
    struct event_base *base = NULL;
    struct event signal_event = {0};
    struct signal_cancel_state state = {
        .event = &signal_event,
        .delete_result = -99,
    };
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "signal-cancel", "could not create event base");
    event_set(&signal_event, SIGUSR1, EV_SIGNAL | EV_PERSIST,
        signal_cancel_callback, &state);
    REQUIRE(event_add(&signal_event, NULL) == 0, "signal-cancel",
        "adding signal event failed");
    event_active(&signal_event, EV_SIGNAL, 3);
    tracef("signal-cancel-before", "calls_inline=%u pending_signal=%d",
        state.calls, event_pending(&signal_event, EV_SIGNAL, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "signal-cancel", "event loop failed");
    tracef("signal-cancel-after",
        "loop_result=%d calls=%u delete_result=%d pending_signal=%d",
        loop_result, state.calls, state.delete_result,
        event_pending(&signal_event, EV_SIGNAL, NULL));

cleanup:
    if (event_initialized(&signal_event))
        (void)event_del(&signal_event);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct turn_state {
    struct event_base *base;
    struct event *timer;
    struct timeval zero;
    char sequence[8];
    size_t length;
    unsigned timer_calls;
    unsigned once_calls;
    int rearm_result;
    int once_result;
};

static void
turn_sequence_add(struct turn_state *state, char marker)
{
    if (state->length + 1 >= sizeof state->sequence)
        return;
    state->sequence[state->length++] = marker;
    state->sequence[state->length] = '\0';
}

static void
turn_once_callback(evutil_socket_t fd, short what, void *argument)
{
    struct turn_state *state = argument;

    (void)fd;
    state->once_calls++;
    turn_sequence_add(state, 'O');
    tracef("turn-once-callback", "call=%u timeout=%d sequence=%s",
        state->once_calls, (what & EV_TIMEOUT) != 0, state->sequence);
}

static void
turn_timer_callback(evutil_socket_t fd, short what, void *argument)
{
    struct turn_state *state = argument;

    (void)fd;
    state->timer_calls++;
    turn_sequence_add(state, 'S');
    state->rearm_result = 0;
    state->once_result = 0;
    if (state->timer_calls == 1) {
        state->rearm_result = event_add(state->timer, &state->zero);
        state->once_result = event_base_once(state->base, -1, EV_TIMEOUT,
            turn_once_callback, state, NULL);
    }
    tracef("turn-timer-callback",
        "call=%u timeout=%d rearm_attempted=%d rearm_result=%d once_result=%d sequence=%s",
        state->timer_calls, (what & EV_TIMEOUT) != 0,
        state->timer_calls == 1, state->rearm_result, state->once_result,
        state->sequence);
}

static int
probe_turn_ordering(void)
{
    struct event_base *base = NULL;
    struct event timer = {0};
    struct turn_state state = {
        .timer = &timer,
        .zero = {0, 0},
        .rearm_result = -99,
        .once_result = -99,
    };
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "turn-ordering", "could not create event base");
    state.base = base;
    event_set(&timer, -1, 0, turn_timer_callback, &state);
    REQUIRE(event_add(&timer, &state.zero) == 0, "turn-ordering",
        "initial timer add failed");

    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "turn-ordering", "first event loop failed");
    tracef("turn-after",
        "turn=1 loop_result=%d sequence=%s timer_calls=%u once_calls=%u pending_timer=%d",
        loop_result, state.sequence, state.timer_calls, state.once_calls,
        event_pending(&timer, EV_TIMEOUT, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "turn-ordering", "second event loop failed");
    tracef("turn-after",
        "turn=2 loop_result=%d sequence=%s timer_calls=%u once_calls=%u pending_timer=%d",
        loop_result, state.sequence, state.timer_calls, state.once_calls,
        event_pending(&timer, EV_TIMEOUT, NULL));

cleanup:
    if (event_initialized(&timer))
        (void)event_del(&timer);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_queued_rearm(void)
{
    struct event_base *base = NULL;
    struct event primary = {0};
    struct event marker = {0};
    struct sequence_state state = {0};
    struct watcher_argument primary_argument = {
        &state, "primary", 'P', 0
    };
    struct watcher_argument marker_argument = { &state, "marker", 'M', 1 };
    const struct timeval far_future = {3600, 0};
    int sockets[2] = {-1, -1};
    int add_result;
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "queued-rearm", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "queued-rearm",
        "socketpair setup failed");
    event_set(&primary, sockets[0], EV_READ, watcher_callback,
        &primary_argument);
    event_set(&marker, -1, 0, watcher_callback, &marker_argument);

    REQUIRE(event_add(&primary, NULL) == 0, "queued-add-null",
        "initial primary add failed");
    sequence_reset(&state, "queued-add-null");
    event_active(&primary, EV_READ, 1);
    event_active(&marker, EV_TIMEOUT, 1);
    add_result = event_add(&primary, NULL);
    REQUIRE(add_result == 0, "queued-add-null", "primary rearm failed");
    tracef("queued-rearm-before",
        "phase=%s add_result=%d pending_primary=%d pending_marker=%d sequence=%s",
        state.phase, add_result,
        event_pending(&primary, EV_READ | EV_TIMEOUT, NULL),
        event_pending(&marker, EV_TIMEOUT, NULL), state.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "queued-add-null", "event loop failed");
    tracef("queued-rearm-after",
        "phase=%s loop_result=%d sequence=%s primary_calls=%u marker_calls=%u pending_primary=%d",
        state.phase, loop_result, state.sequence, state.calls[0],
        state.calls[1], event_pending(&primary, EV_READ | EV_TIMEOUT, NULL));

    memset(state.calls, 0, sizeof state.calls);
    REQUIRE(event_add(&primary, NULL) == 0, "queued-read-timeout-rearm",
        "initial primary add failed");
    sequence_reset(&state, "queued-read-timeout-rearm");
    event_active(&primary, EV_READ, 1);
    event_active(&marker, EV_TIMEOUT, 1);
    add_result = event_add(&primary, &far_future);
    REQUIRE(add_result == 0, "queued-read-timeout-rearm",
        "primary timeout rearm failed");
    tracef("queued-rearm-before",
        "phase=%s add_result=%d pending_primary=%d pending_marker=%d sequence=%s",
        state.phase, add_result,
        event_pending(&primary, EV_READ | EV_TIMEOUT, NULL),
        event_pending(&marker, EV_TIMEOUT, NULL), state.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "queued-read-timeout-rearm",
        "event loop failed");
    tracef("queued-rearm-after",
        "phase=%s loop_result=%d sequence=%s primary_calls=%u marker_calls=%u pending_primary=%d",
        state.phase, loop_result, state.sequence, state.calls[0],
        state.calls[1], event_pending(&primary, EV_READ | EV_TIMEOUT, NULL));

    memset(state.calls, 0, sizeof state.calls);
    REQUIRE(event_add(&primary, NULL) == 0, "queued-timeout-rearm",
        "initial primary add failed");
    sequence_reset(&state, "queued-timeout-rearm");
    event_active(&primary, EV_TIMEOUT, 1);
    event_active(&marker, EV_TIMEOUT, 1);
    add_result = event_add(&primary, &far_future);
    REQUIRE(add_result == 0, "queued-timeout-rearm",
        "primary timeout rearm failed");
    tracef("queued-rearm-before",
        "phase=%s add_result=%d pending_primary=%d pending_marker=%d sequence=%s",
        state.phase, add_result,
        event_pending(&primary, EV_READ | EV_TIMEOUT, NULL),
        event_pending(&marker, EV_TIMEOUT, NULL), state.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "queued-timeout-rearm", "event loop failed");
    tracef("queued-rearm-after",
        "phase=%s loop_result=%d sequence=%s primary_calls=%u marker_calls=%u pending_primary=%d",
        state.phase, loop_result, state.sequence, state.calls[0],
        state.calls[1], event_pending(&primary, EV_READ | EV_TIMEOUT, NULL));
    REQUIRE(state.callback_error == 0, "queued-rearm", "sequence overflow");

cleanup:
    if (event_initialized(&primary))
        (void)event_del(&primary);
    if (event_initialized(&marker))
        (void)event_del(&marker);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct signal_rearm_state {
    struct sequence_state sequence;
    struct event signal_event;
    struct event marker;
    int delete_first;
    int delete_result;
    int add_result;
};

static void
signal_rearm_callback(evutil_socket_t fd, short what, void *argument)
{
    struct signal_rearm_state *state = argument;
    int attempted;

    state->sequence.calls[0]++;
    sequence_add(&state->sequence, 'S');
    attempted = state->sequence.calls[0] == 1;
    if (attempted) {
        if (state->delete_first)
            state->delete_result = event_del(&state->signal_event);
        state->add_result = event_add(&state->signal_event, NULL);
    }
    tracef("signal-rearm-callback",
        "phase=%s call=%u fd_is_usr1=%d signal=%d attempted=%d delete_first=%d delete_result=%d add_result=%d pending_signal=%d sequence=%s",
        state->sequence.phase, state->sequence.calls[0], fd == SIGUSR1,
        (what & EV_SIGNAL) != 0, attempted, state->delete_first,
        state->delete_result, state->add_result,
        event_pending(&state->signal_event, EV_SIGNAL, NULL),
        state->sequence.sequence);
}

static int
run_signal_rearm_phase(struct signal_rearm_state *state, const char *phase,
    int delete_first)
{
    struct watcher_argument marker_argument = {
        &state->sequence, "marker", 'M', 1
    };
    int loop_result;

    state->delete_first = delete_first;
    state->delete_result = -99;
    state->add_result = -99;
    sequence_reset(&state->sequence, phase);
    event_set(&state->signal_event, SIGUSR1, EV_SIGNAL | EV_PERSIST,
        signal_rearm_callback, state);
    event_set(&state->marker, -1, 0, watcher_callback, &marker_argument);
    if (event_add(&state->signal_event, NULL) != 0)
        return -1;
    event_active(&state->signal_event, EV_SIGNAL, 3);
    event_active(&state->marker, EV_TIMEOUT, 1);
    tracef("signal-rearm-before",
        "phase=%s calls_inline=%u pending_signal=%d pending_marker=%d sequence=%s",
        phase, state->sequence.calls[0],
        event_pending(&state->signal_event, EV_SIGNAL, NULL),
        event_pending(&state->marker, EV_TIMEOUT, NULL),
        state->sequence.sequence);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    if (loop_result < 0)
        return -1;
    tracef("signal-rearm-after",
        "phase=%s loop_result=%d sequence=%s signal_calls=%u marker_calls=%u delete_result=%d add_result=%d pending_signal=%d",
        phase, loop_result, state->sequence.sequence, state->sequence.calls[0],
        state->sequence.calls[1], state->delete_result, state->add_result,
        event_pending(&state->signal_event, EV_SIGNAL, NULL));
    return 0;
}

static int
probe_signal_rearm(void)
{
    struct event_base *base = NULL;
    struct signal_rearm_state add_only = {0};
    struct signal_rearm_state delete_add = {0};
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "signal-rearm", "could not create event base");
    REQUIRE(run_signal_rearm_phase(&add_only, "signal-add-only", 0) == 0,
        "signal-add-only", "signal add-only phase failed");
    REQUIRE(run_signal_rearm_phase(&delete_add, "signal-delete-add", 1) == 0,
        "signal-delete-add", "signal delete/add phase failed");
    REQUIRE(add_only.sequence.callback_error == 0 &&
        delete_add.sequence.callback_error == 0, "signal-rearm",
        "sequence overflow");

cleanup:
    if (event_initialized(&add_only.signal_event))
        (void)event_del(&add_only.signal_event);
    if (event_initialized(&add_only.marker))
        (void)event_del(&add_only.marker);
    if (event_initialized(&delete_add.signal_event))
        (void)event_del(&delete_add.signal_event);
    if (event_initialized(&delete_add.marker))
        (void)event_del(&delete_add.marker);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct deadline_order_state {
    char sequence[4];
    size_t length;
};

struct deadline_order_argument {
    struct deadline_order_state *state;
    char marker;
};

static void
deadline_order_callback(evutil_socket_t fd, short what, void *argument)
{
    struct deadline_order_argument *timer = argument;

    (void)fd;
    (void)what;
    if (timer->state->length + 1 < sizeof timer->state->sequence) {
        timer->state->sequence[timer->state->length++] = timer->marker;
        timer->state->sequence[timer->state->length] = '\0';
    }
}

static int
wait_monotonic_ms(long milliseconds)
{
    struct timespec deadline;
    int wait_result;

    if (clock_gettime(CLOCK_MONOTONIC, &deadline) != 0)
        return -1;
    deadline.tv_nsec += (milliseconds % 1000) * 1000000L;
    deadline.tv_sec += milliseconds / 1000 + deadline.tv_nsec / 1000000000L;
    deadline.tv_nsec %= 1000000000L;
    do {
        wait_result = clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME,
            &deadline, NULL);
    } while (wait_result == EINTR);
    if (wait_result != 0) {
        errno = wait_result;
        return -1;
    }
    return 0;
}

static int
probe_deadline_ordering(void)
{
    struct event_base *base = NULL;
    struct event later = {0};
    struct event earlier = {0};
    struct deadline_order_state state = {0};
    struct deadline_order_argument later_argument = { &state, 'L' };
    struct deadline_order_argument earlier_argument = { &state, 'E' };
    const struct timeval later_delay = {0, 60000};
    const struct timeval earlier_delay = {0, 20000};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "deadline-ordering", "could not create event base");
    event_set(&later, -1, 0, deadline_order_callback, &later_argument);
    event_set(&earlier, -1, 0, deadline_order_callback, &earlier_argument);
    REQUIRE(event_add(&later, &later_delay) == 0, "deadline-ordering",
        "adding later timer failed");
    REQUIRE(event_add(&earlier, &earlier_delay) == 0, "deadline-ordering",
        "adding earlier timer failed");
    REQUIRE(wait_monotonic_ms(100) == 0, "deadline-ordering",
        "bounded monotonic expiry wait failed");

    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "deadline-ordering", "event loop failed");
    tracef("deadline-order-after", "sequence=%s", state.sequence);

cleanup:
    if (event_initialized(&later))
        (void)event_del(&later);
    if (event_initialized(&earlier))
        (void)event_del(&earlier);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct mask_pending_state {
    struct event *event;
    unsigned calls;
    short mask;
};

static void
mask_pending_callback(evutil_socket_t fd, short what, void *argument)
{
    struct mask_pending_state *state = argument;

    (void)fd;
    state->calls++;
    state->mask = what;
    tracef("io-timeout-callback",
        "call=%u read=%d timeout=%d pending_read=%d pending_timeout=%d",
        state->calls, (what & EV_READ) != 0, (what & EV_TIMEOUT) != 0,
        event_pending(state->event, EV_READ, NULL),
        event_pending(state->event, EV_TIMEOUT, NULL));
}

static int
probe_io_timeout_same_turn(void)
{
    struct event_base *base = NULL;
    struct event watched = {0};
    struct mask_pending_state state = { .event = &watched };
    const struct timeval zero = {0, 0};
    int sockets[2] = {-1, -1};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "io-timeout-same-turn",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "io-timeout-same-turn",
        "socketpair setup failed");
    event_set(&watched, sockets[0], EV_READ, mask_pending_callback, &state);
    REQUIRE(event_add(&watched, &zero) == 0, "io-timeout-same-turn",
        "adding read timeout failed");
    REQUIRE(write_one(sockets[1]) == 0, "io-timeout-same-turn",
        "peer write failed");

    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "io-timeout-same-turn", "event loop failed");
    tracef("io-timeout-after",
        "loop_result=%d calls=%u read=%d timeout=%d pending_read=%d pending_timeout=%d",
        loop_result, state.calls, (state.mask & EV_READ) != 0,
        (state.mask & EV_TIMEOUT) != 0,
        event_pending(&watched, EV_READ, NULL),
        event_pending(&watched, EV_TIMEOUT, NULL));
    REQUIRE(read_one(sockets[0]) == 0, "io-timeout-same-turn",
        "peer byte drain failed");

cleanup:
    if (event_initialized(&watched))
        (void)event_del(&watched);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct zero_persist_state {
    unsigned calls;
};

static void
zero_persist_callback(evutil_socket_t fd, short what, void *argument)
{
    struct zero_persist_state *state = argument;

    (void)fd;
    state->calls++;
    tracef("zero-persist-callback", "call=%u timeout=%d", state->calls,
        (what & EV_TIMEOUT) != 0);
}

static int
probe_persistent_zero_timer(void)
{
    struct event_base *base = NULL;
    struct event timer = {0};
    struct zero_persist_state state = {0};
    const struct timeval zero = {0, 0};
    int loop_result;
    int result = 0;
    unsigned turn;

    base = new_fixed_base();
    REQUIRE(base != NULL, "persistent-zero-timer",
        "could not create event base");
    event_set(&timer, -1, EV_PERSIST, zero_persist_callback, &state);
    REQUIRE(event_add(&timer, &zero) == 0, "persistent-zero-timer",
        "adding persistent zero timer failed");

    for (turn = 1; turn <= 2; turn++) {
        loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
        REQUIRE(loop_result >= 0, "persistent-zero-timer",
            "event loop turn failed");
        tracef("zero-persist-after",
            "turn=%u loop_result=%d calls=%u pending_timeout=%d", turn,
            loop_result, state.calls, event_pending(&timer, EV_TIMEOUT, NULL));
    }

cleanup:
    if (event_initialized(&timer))
        (void)event_del(&timer);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_mixed_rearm_cancel(void)
{
    struct event_base *base = NULL;
    struct event primary = {0};
    struct event marker = {0};
    struct sequence_state state = {0};
    struct watcher_argument primary_argument = {
        &state, "primary", 'P', 0
    };
    struct watcher_argument marker_argument = { &state, "marker", 'M', 1 };
    const struct timeval far_future = {3600, 0};
    int sockets[2] = {-1, -1};
    int add_result;
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "mixed-rearm-cancel",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "mixed-rearm-cancel",
        "socketpair setup failed");
    event_set(&primary, sockets[0], EV_READ, watcher_callback,
        &primary_argument);
    event_set(&marker, -1, 0, watcher_callback, &marker_argument);
    sequence_reset(&state, "mixed-rearm-cancel");
    event_active(&primary, EV_READ | EV_TIMEOUT, 1);
    event_active(&marker, EV_TIMEOUT, 1);
    add_result = event_add(&primary, &far_future);
    REQUIRE(add_result == 0, "mixed-rearm-cancel", "primary rearm failed");
    tracef("mixed-rearm-before",
        "add_result=%d pending_primary=%d pending_marker=%d sequence=%s",
        add_result, event_pending(&primary, EV_READ | EV_TIMEOUT, NULL),
        event_pending(&marker, EV_TIMEOUT, NULL), state.sequence);

    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "mixed-rearm-cancel", "event loop failed");
    tracef("mixed-rearm-after",
        "loop_result=%d sequence=%s primary_calls=%u marker_calls=%u pending_primary=%d",
        loop_result, state.sequence, state.calls[0], state.calls[1],
        event_pending(&primary, EV_READ | EV_TIMEOUT, NULL));

cleanup:
    if (event_initialized(&primary))
        (void)event_del(&primary);
    if (event_initialized(&marker))
        (void)event_del(&marker);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct signal_pending_state {
    struct event *event;
    unsigned calls;
};

static void
signal_pending_callback(evutil_socket_t fd, short what, void *argument)
{
    struct signal_pending_state *state = argument;

    state->calls++;
    tracef("signal-pending-callback",
        "call=%u fd_is_usr1=%d read=%d signal=%d pending_read=%d pending_signal=%d",
        state->calls, fd == SIGUSR1, (what & EV_READ) != 0,
        (what & EV_SIGNAL) != 0, event_pending(state->event, EV_READ, NULL),
        event_pending(state->event, EV_SIGNAL, NULL));
}

static int
probe_signal_inflight_pending(void)
{
    struct event_base *base = NULL;
    struct event signal_event = {0};
    struct signal_pending_state state = { .event = &signal_event };
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "signal-inflight-pending",
        "could not create event base");
    event_set(&signal_event, SIGUSR1, EV_SIGNAL | EV_PERSIST,
        signal_pending_callback, &state);
    REQUIRE(event_add(&signal_event, NULL) == 0, "signal-inflight-pending",
        "adding signal event failed");
    event_active(&signal_event, EV_SIGNAL | EV_READ, 2);

    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "signal-inflight-pending", "event loop failed");
    tracef("signal-pending-after",
        "loop_result=%d calls=%u pending_read=%d pending_signal=%d",
        loop_result, state.calls,
        event_pending(&signal_event, EV_READ, NULL),
        event_pending(&signal_event, EV_SIGNAL, NULL));

cleanup:
    if (event_initialized(&signal_event))
        (void)event_del(&signal_event);
    if (base != NULL)
        event_base_free(base);
    return result;
}

enum held_rearm_mode {
    HELD_CALLBACK_REARM,
    HELD_PERSISTENT_EXPIRY,
};

struct held_rearm_state {
    struct sequence_state sequence;
    struct event *event_a;
    enum held_rearm_mode mode;
    short masks[4];
    size_t mask_count;
    int rearm_result;
};

struct held_rearm_argument {
    struct held_rearm_state *state;
    char marker;
    unsigned index;
};

static void
held_rearm_callback(evutil_socket_t fd, short what, void *argument)
{
    static const struct timeval one_second = {1, 0};
    struct held_rearm_argument *watcher = argument;
    struct held_rearm_state *state = watcher->state;

    (void)fd;
    state->sequence.calls[watcher->index]++;
    sequence_add(&state->sequence, watcher->marker);
    if (state->mask_count >= sizeof state->masks / sizeof state->masks[0]) {
        state->sequence.callback_error = 1;
        return;
    }
    state->masks[state->mask_count++] = what;

    if (watcher->marker != 'A')
        return;
    if (state->mode == HELD_CALLBACK_REARM &&
        state->sequence.calls[watcher->index] == 1)
        state->rearm_result = event_add(state->event_a, NULL);
    else if (state->mode == HELD_PERSISTENT_EXPIRY &&
        (what & EV_TIMEOUT) != 0)
        state->rearm_result = event_add(state->event_a, &one_second);
    if (state->rearm_result != 0)
        state->sequence.callback_error = 1;
}

static void
held_rearm_reset(struct held_rearm_state *state, const char *phase)
{
    sequence_reset(&state->sequence, phase);
    state->mask_count = 0;
}

static int
probe_held_callback_rearm(void)
{
    struct event_base *base = NULL;
    struct event event_a = {0};
    struct event event_b = {0};
    struct held_rearm_state state = {
        .event_a = &event_a,
        .mode = HELD_CALLBACK_REARM,
        .rearm_result = -99,
    };
    struct held_rearm_argument argument_a = { &state, 'A', 0 };
    struct held_rearm_argument argument_b = { &state, 'B', 1 };
    int sockets[2] = {-1, -1};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "held-callback-rearm",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "held-callback-rearm",
        "socketpair setup failed");
    event_set(&event_a, sockets[0], EV_READ, held_rearm_callback,
        &argument_a);
    event_set(&event_b, sockets[0], EV_READ | EV_PERSIST,
        held_rearm_callback, &argument_b);
    REQUIRE(event_add(&event_a, NULL) == 0, "held-callback-rearm",
        "adding watcher A failed");
    REQUIRE(event_add(&event_b, NULL) == 0, "held-callback-rearm",
        "adding watcher B failed");
    REQUIRE(write_one(sockets[1]) == 0, "held-callback-rearm",
        "peer write failed");

    held_rearm_reset(&state, "first");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("held-rearm-after",
        "phase=first loop_result=%d add_order=AB unread_bytes=1 sequence=%s rearm_result=%d",
        loop_result, state.sequence.sequence, state.rearm_result);
    REQUIRE(loop_result == 0 && strcmp(state.sequence.sequence, "BA") == 0 &&
        state.mask_count == 2 && state.masks[0] == EV_READ &&
        state.masks[1] == EV_READ && state.rearm_result == 0,
        "held-callback-rearm", "first dispatch contract mismatch");

    held_rearm_reset(&state, "second");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("held-rearm-after",
        "phase=second loop_result=%d unread_bytes=1 sequence=%s calls_a=%u calls_b=%u",
        loop_result, state.sequence.sequence, state.sequence.calls[0],
        state.sequence.calls[1]);
    REQUIRE(loop_result == 0 && strcmp(state.sequence.sequence, "AB") == 0 &&
        state.mask_count == 2 && state.masks[0] == EV_READ &&
        state.masks[1] == EV_READ && state.sequence.calls[0] == 2 &&
        state.sequence.calls[1] == 2 && state.sequence.callback_error == 0,
        "held-callback-rearm", "second dispatch contract mismatch");

cleanup:
    if (event_initialized(&event_a))
        (void)event_del(&event_a);
    if (event_initialized(&event_b))
        (void)event_del(&event_b);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_held_persistent_expiry(void)
{
    struct event_base *base = NULL;
    struct event event_a = {0};
    struct event event_b = {0};
    struct held_rearm_state state = {
        .event_a = &event_a,
        .mode = HELD_PERSISTENT_EXPIRY,
        .rearm_result = -99,
    };
    struct held_rearm_argument argument_a = { &state, 'A', 0 };
    struct held_rearm_argument argument_b = { &state, 'B', 1 };
    const struct timeval short_timeout = {0, 10000};
    int sockets[2] = {-1, -1};
    int loop_result;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "held-persistent-expiry",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "held-persistent-expiry",
        "socketpair setup failed");
    event_set(&event_a, sockets[0], EV_READ | EV_PERSIST,
        held_rearm_callback, &argument_a);
    event_set(&event_b, sockets[0], EV_READ | EV_PERSIST,
        held_rearm_callback, &argument_b);
    REQUIRE(event_add(&event_a, &short_timeout) == 0,
        "held-persistent-expiry", "adding timed watcher A failed");
    REQUIRE(event_add(&event_b, NULL) == 0, "held-persistent-expiry",
        "adding watcher B failed");
    REQUIRE(wait_monotonic_ms(25) == 0, "held-persistent-expiry",
        "bounded monotonic expiry wait failed");

    held_rearm_reset(&state, "timeout");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("held-expiry-after",
        "phase=timeout loop_result=%d add_order=AB timer_a_us=10000 socket_bytes=0 sequence=%s rearm_1s_result=%d",
        loop_result, state.sequence.sequence, state.rearm_result);
    REQUIRE(loop_result == 0 && strcmp(state.sequence.sequence, "A") == 0 &&
        state.mask_count == 1 && state.masks[0] == EV_TIMEOUT &&
        state.rearm_result == 0, "held-persistent-expiry",
        "timer expiry contract mismatch");

    REQUIRE(write_one(sockets[1]) == 0, "held-persistent-expiry",
        "peer write failed");
    held_rearm_reset(&state, "io");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("held-expiry-after",
        "phase=io loop_result=%d unread_bytes=1 sequence=%s calls_a=%u calls_b=%u",
        loop_result, state.sequence.sequence, state.sequence.calls[0],
        state.sequence.calls[1]);
    REQUIRE(loop_result == 0 && strcmp(state.sequence.sequence, "AB") == 0 &&
        state.mask_count == 2 && state.masks[0] == EV_READ &&
        state.masks[1] == EV_READ && state.sequence.calls[0] == 2 &&
        state.sequence.calls[1] == 1 && state.sequence.callback_error == 0,
        "held-persistent-expiry", "post-expiry I/O contract mismatch");

cleanup:
    if (event_initialized(&event_a))
        (void)event_del(&event_a);
    if (event_initialized(&event_b))
        (void)event_del(&event_b);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct disarmed_active_state {
    struct event *event;
    unsigned calls;
    short mask;
    short pending_read;
    short pending_timeout;
};

static void
disarmed_active_callback(evutil_socket_t fd, short what, void *argument)
{
    struct disarmed_active_state *state = argument;

    (void)fd;
    state->calls++;
    state->mask = what;
    state->pending_read = event_pending(state->event, EV_READ, NULL);
    state->pending_timeout = event_pending(state->event, EV_TIMEOUT, NULL);
    tracef("disarmed-active-callback",
        "calls=%u read=%d timeout=%d pending_read=%d pending_timeout=%d",
        state->calls, (what & EV_READ) != 0, (what & EV_TIMEOUT) != 0,
        state->pending_read, state->pending_timeout);
}

static void
trace_disarmed_active_state(const char *phase, struct event *event)
{
    tracef("disarmed-active-state",
        "phase=%s initialized=%d pending_read=%d pending_timeout=%d", phase,
        event_initialized(event), event_pending(event, EV_READ, NULL),
        event_pending(event, EV_TIMEOUT, NULL));
}

static int
probe_disarmed_persistent_active(void)
{
    struct event_base *base = NULL;
    struct event watched = {0};
    struct disarmed_active_state state = { .event = &watched };
    const struct timeval long_interval = {3600, 0};
    int sockets[2] = {-1, -1};
    int loop_result = -99;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "disarmed-persistent-active",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "disarmed-persistent-active",
        "socketpair setup failed");
    event_set(&watched, sockets[0], EV_READ | EV_PERSIST,
        disarmed_active_callback, &state);
    REQUIRE(event_add(&watched, &long_interval) == 0,
        "disarmed-persistent-active", "adding timed watcher failed");
    trace_disarmed_active_state("armed", &watched);
    REQUIRE(event_initialized(&watched) &&
        event_pending(&watched, EV_READ, NULL) == EV_READ &&
        event_pending(&watched, EV_TIMEOUT, NULL) == EV_TIMEOUT,
        "disarmed-persistent-active", "armed state mismatch");

    REQUIRE(event_del(&watched) == 0, "disarmed-persistent-active",
        "deleting timed watcher failed");
    trace_disarmed_active_state("disarmed", &watched);
    REQUIRE(event_initialized(&watched) &&
        event_pending(&watched, EV_READ | EV_TIMEOUT, NULL) == 0,
        "disarmed-persistent-active", "disarmed state mismatch");

    event_active(&watched, EV_READ, 1);
    trace_disarmed_active_state("activated", &watched);
    REQUIRE(event_initialized(&watched) &&
        event_pending(&watched, EV_READ, NULL) == EV_READ &&
        event_pending(&watched, EV_TIMEOUT, NULL) == 0,
        "disarmed-persistent-active", "activated state mismatch");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("disarmed-active-after",
        "loop_result=%d calls=%u read=%d timeout=%d pending_read=%d pending_timeout=%d",
        loop_result, state.calls, (state.mask & EV_READ) != 0,
        (state.mask & EV_TIMEOUT) != 0,
        event_pending(&watched, EV_READ, NULL),
        event_pending(&watched, EV_TIMEOUT, NULL));
    REQUIRE(loop_result == 0 && state.calls == 1 && state.mask == EV_READ &&
        state.pending_read == EV_READ && state.pending_timeout == EV_TIMEOUT &&
        event_pending(&watched, EV_READ, NULL) == EV_READ &&
        event_pending(&watched, EV_TIMEOUT, NULL) == EV_TIMEOUT,
        "disarmed-persistent-active", "post-dispatch state mismatch");

cleanup:
    if (event_initialized(&watched))
        (void)event_del(&watched);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct automatic_rearm_failure_state {
    struct event *event;
    unsigned calls;
    short mask;
    short pending_read;
    short pending_timeout;
    int callback_errno;
};

static void
automatic_rearm_failure_callback(evutil_socket_t fd, short what,
    void *argument)
{
    struct automatic_rearm_failure_state *state = argument;

    (void)fd;
    state->calls++;
    state->mask = what;
    state->callback_errno = errno;
    state->pending_read = event_pending(state->event, EV_READ, NULL);
    state->pending_timeout = event_pending(state->event, EV_TIMEOUT, NULL);
    tracef("auto-rearm-failure-callback",
        "calls=%u read=%d timeout=%d pending_read=%d pending_timeout=%d errno=%d",
        state->calls, (what & EV_READ) != 0, (what & EV_TIMEOUT) != 0,
        state->pending_read, state->pending_timeout, state->callback_errno);
}

static int
probe_automatic_rearm_allocation_failure(void)
{
    struct event_base *base = NULL;
    struct event watched = {0};
    struct event *dummy_timers = NULL;
    struct automatic_rearm_failure_state state = { .event = &watched };
    const struct timeval retained_interval = {3600, 0};
    const struct timeval far_future = {7200, 0};
    size_t heap_capacity = 0;
    size_t i;
    int sockets[2] = {-1, -1};
    int loop_result = -99;
    int loop_errno = 0;
    int result = 0;

    event_set_mem_functions(probe_malloc, probe_realloc, probe_free);
    base = new_fixed_base();
    REQUIRE(base != NULL, "auto-rearm-allocation-failure",
        "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "auto-rearm-allocation-failure",
        "socketpair setup failed");
    event_set(&watched, sockets[0], EV_READ | EV_PERSIST,
        automatic_rearm_failure_callback, &state);

    observed_realloc_size = 0;
    observe_next_realloc = 1;
    REQUIRE(event_add(&watched, &retained_interval) == 0,
        "auto-rearm-allocation-failure", "adding timed watcher failed");
    observe_next_realloc = 0;
    REQUIRE(observed_realloc_size != 0 &&
        observed_realloc_size % sizeof(struct event *) == 0,
        "auto-rearm-allocation-failure",
        "timeheap capacity allocation was not observed");
    heap_capacity = observed_realloc_size / sizeof(struct event *);
    tracef("auto-rearm-heap",
        "observed_capacity=%zu allocation_bytes=%zu", heap_capacity,
        observed_realloc_size);

    REQUIRE(event_del(&watched) == 0, "auto-rearm-allocation-failure",
        "deleting timed watcher failed");
    dummy_timers = calloc(heap_capacity, sizeof *dummy_timers);
    REQUIRE(dummy_timers != NULL, "auto-rearm-allocation-failure",
        "allocating dummy timer owners failed");
    for (i = 0; i < heap_capacity; i++) {
        event_set(&dummy_timers[i], -1, 0,
            automatic_rearm_failure_callback, &state);
        REQUIRE(event_add(&dummy_timers[i], &far_future) == 0,
            "auto-rearm-allocation-failure", "filling timeheap failed");
    }

    allocator_failure_fired = 0;
    allocator_failure_size = 0;
    fail_next_realloc = 1;
    event_active(&watched, EV_READ, 1);
    tracef("auto-rearm-failure-before",
        "pending_read=%d pending_timeout=%d failure_armed=%d",
        event_pending(&watched, EV_READ, NULL),
        event_pending(&watched, EV_TIMEOUT, NULL), fail_next_realloc);
    errno = 0;
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    loop_errno = errno;
    tracef("auto-rearm-failure-after",
        "loop_result=%d failure_fired=%u failure_bytes=%zu calls=%u read=%d timeout=%d pending_read=%d pending_timeout=%d errno=%d",
        loop_result, allocator_failure_fired, allocator_failure_size,
        state.calls, (state.mask & EV_READ) != 0,
        (state.mask & EV_TIMEOUT) != 0,
        event_pending(&watched, EV_READ, NULL),
        event_pending(&watched, EV_TIMEOUT, NULL), loop_errno);
    REQUIRE(loop_result == 0 && allocator_failure_fired == 1 &&
        allocator_failure_size == heap_capacity * 2 * sizeof(struct event *) &&
        state.calls == 1 && state.mask == EV_READ &&
        state.pending_read == 0 && state.pending_timeout == 0 &&
        event_pending(&watched, EV_READ | EV_TIMEOUT, NULL) == 0,
        "auto-rearm-allocation-failure",
        "automatic rearm failure delivery contract mismatch");

cleanup:
    fail_next_realloc = 0;
    if (event_initialized(&watched))
        (void)event_del(&watched);
    if (dummy_timers != NULL) {
        for (i = 0; i < heap_capacity; i++) {
            if (event_initialized(&dummy_timers[i]))
                (void)event_del(&dummy_timers[i]);
        }
    }
    free(dummy_timers);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct probe_case {
    const char *name;
    int (*run)(void);
};

static const struct probe_case probe_cases[] = {
    { "same-fd-watchers", probe_same_fd_watchers },
    { "read-write-interests", probe_read_write_interests },
    { "manual-ready", probe_manual_ready },
    { "repeated-active", probe_repeated_active },
    { "signal-cancel", probe_signal_cancel },
    { "turn-ordering", probe_turn_ordering },
    { "queued-rearm", probe_queued_rearm },
    { "signal-rearm", probe_signal_rearm },
    { "deadline-ordering", probe_deadline_ordering },
    { "io-timeout-same-turn", probe_io_timeout_same_turn },
    { "persistent-zero-timer", probe_persistent_zero_timer },
    { "mixed-rearm-cancel", probe_mixed_rearm_cancel },
    { "signal-inflight-pending", probe_signal_inflight_pending },
    { "held-callback-rearm", probe_held_callback_rearm },
    { "held-persistent-expiry", probe_held_persistent_expiry },
    { "disarmed-persistent-active", probe_disarmed_persistent_active },
    { "automatic-rearm-allocation-failure",
        probe_automatic_rearm_allocation_failure },
};

int
main(int argc, char **argv)
{
    size_t i;

    if (argc == 2 && strcmp(argv[1], "--list") == 0) {
        for (i = 0; i < sizeof probe_cases / sizeof probe_cases[0]; i++)
            puts(probe_cases[i].name);
        return 0;
    }
    if (argc != 2) {
        fprintf(stderr, "usage: reactor_contract CASE\n");
        return 2;
    }
    if (strcmp(LIBEVENT_VERSION, "2.1.13-stable") != 0 ||
        strcmp(event_get_version(), "2.1.13-stable") != 0) {
        fprintf(stderr,
            "FAIL case=startup stage=version compile=%s runtime=%s expected=2.1.13-stable\n",
            LIBEVENT_VERSION, event_get_version());
        return 1;
    }

    current_case = argv[1];
    tracef("version", "compile=%s runtime=%s test_only=1", LIBEVENT_VERSION,
        event_get_version());
    for (i = 0; i < sizeof probe_cases / sizeof probe_cases[0]; i++) {
        if (strcmp(argv[1], probe_cases[i].name) == 0)
            return probe_cases[i].run();
    }
    fprintf(stderr, "FAIL case=%s stage=dispatch unknown-case\n", argv[1]);
    return 2;
}
