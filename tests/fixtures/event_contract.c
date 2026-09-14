#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

#include <event2/buffer.h>
#include <event2/bufferevent.h>
#include <event2/bufferevent_compat.h>
#include <event2/event.h>
#include <event2/event_compat.h>
#include <event2/event_struct.h>
#include <event2/util.h>

_Static_assert(LIBEVENT_VERSION_NUMBER == 0x02010d00,
    "event_contract.c requires libevent 2.1.13 headers");

static const char *current_case = "startup";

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
trace_bytes(const char *stage, const char *label, const unsigned char *data,
    size_t length)
{
    size_t i;

    printf("case=%s stage=%s %s_len=%zu %s_hex=", current_case, stage,
        label, length, label);
    for (i = 0; i < length; i++)
        printf("%02x", data[i]);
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
write_exact(int fd, const void *data, size_t length)
{
    const unsigned char *cursor = data;
    size_t written = 0;

    while (written < length) {
        ssize_t n = write(fd, cursor + written, length - written);

        if (n > 0) {
            written += (size_t)n;
            continue;
        }
        if (n < 0 && errno == EINTR)
            continue;
        return -1;
    }
    return 0;
}

struct event_state {
    struct event *event;
    unsigned calls;
    int callback_pending;
};

static void
event_state_callback(evutil_socket_t fd, short what, void *argument)
{
    struct event_state *state = argument;

    (void)fd;
    state->calls++;
    state->callback_pending = event_pending(state->event, EV_TIMEOUT, NULL);
    tracef("event-state-callback",
        "call=%u timeout=%d pending_timeout=%d initialized=%d", state->calls,
        (what & EV_TIMEOUT) != 0, state->callback_pending,
        event_initialized(state->event));
}

static int
probe_event_state(void)
{
    struct event_base *base = NULL;
    struct event event = {0};
    struct event_state state = { .event = &event };
    struct timeval zero = {0, 0};
    int result = 0;
    int loop_result;

    tracef("event-zero", "initialized=%d pending_timeout=%d",
        event_initialized(&event), event_pending(&event, EV_TIMEOUT, NULL));
    base = new_fixed_base();
    REQUIRE(base != NULL, "event-state", "could not create event base");

    event_set(&event, -1, 0, event_state_callback, &state);
    tracef("event-set", "initialized=%d pending_timeout=%d",
        event_initialized(&event), event_pending(&event, EV_TIMEOUT, NULL));

    REQUIRE(event_add(&event, &zero) == 0, "event-add",
        "event_add failed");
    tracef("event-add", "initialized=%d pending_timeout=%d",
        event_initialized(&event), event_pending(&event, EV_TIMEOUT, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("event-after-callback",
        "loop_result=%d calls=%u callback_pending_timeout=%d pending_timeout=%d initialized=%d",
        loop_result, state.calls, state.callback_pending,
        event_pending(&event, EV_TIMEOUT, NULL), event_initialized(&event));

    REQUIRE(event_add(&event, &zero) == 0, "event-readd",
        "second event_add failed");
    REQUIRE(event_del(&event) == 0, "event-del", "event_del failed");
    tracef("event-del", "initialized=%d pending_timeout=%d calls=%u",
        event_initialized(&event), event_pending(&event, EV_TIMEOUT, NULL),
        state.calls);

cleanup:
    if (event_initialized(&event))
        (void)event_del(&event);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct active_state {
    const char *name;
    unsigned calls;
};

static void
active_callback(evutil_socket_t fd, short what, void *argument)
{
    struct active_state *state = argument;

    (void)fd;
    state->calls++;
    tracef("event-active-callback", "name=%s call=%u signal=%d read=%d",
        state->name, state->calls, (what & EV_SIGNAL) != 0,
        (what & EV_READ) != 0);
}

static int
probe_event_active(void)
{
    struct event_base *base = NULL;
    struct event normal = {0};
    struct event signal_event = {0};
    struct active_state normal_state = { .name = "normal" };
    struct active_state signal_state = { .name = "signal" };
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "event-active", "could not create event base");
    event_set(&normal, -1, 0, active_callback, &normal_state);
    event_set(&signal_event, SIGUSR1, EV_SIGNAL | EV_PERSIST, active_callback,
        &signal_state);

    event_active(&normal, EV_READ, 3);
    tracef("event-active-normal-queued",
        "calls_inline=%u pending_read=%d", normal_state.calls,
        event_pending(&normal, EV_READ, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("event-active-normal-after", "loop_result=%d calls=%u",
        loop_result, normal_state.calls);

    event_active(&signal_event, EV_SIGNAL, 3);
    tracef("event-active-signal-queued",
        "calls_inline=%u pending_signal=%d", signal_state.calls,
        event_pending(&signal_event, EV_SIGNAL, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("event-active-signal-after", "loop_result=%d calls=%u",
        loop_result, signal_state.calls);

cleanup:
    if (event_initialized(&normal))
        (void)event_del(&normal);
    if (event_initialized(&signal_event))
        (void)event_del(&signal_event);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct cancel_state {
    struct event *other;
    unsigned first_calls;
    unsigned other_calls;
    int delete_result;
};

static void
cancel_first_callback(evutil_socket_t fd, short what, void *argument)
{
    struct cancel_state *state = argument;

    (void)fd;
    (void)what;
    state->first_calls++;
    state->delete_result = event_del(state->other);
    tracef("cancel-callback", "name=first call=%u delete_other=%d",
        state->first_calls, state->delete_result);
}

static void
cancel_other_callback(evutil_socket_t fd, short what, void *argument)
{
    struct cancel_state *state = argument;

    (void)fd;
    (void)what;
    state->other_calls++;
    tracef("cancel-callback", "name=other call=%u", state->other_calls);
}

static int
probe_cancel_queued(void)
{
    struct event_base *base = NULL;
    struct event first = {0};
    struct event other = {0};
    struct cancel_state state = { .other = &other, .delete_result = -99 };
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "cancel", "could not create event base");
    event_set(&first, -1, 0, cancel_first_callback, &state);
    event_set(&other, -1, 0, cancel_other_callback, &state);
    event_active(&first, EV_TIMEOUT, 1);
    event_active(&other, EV_TIMEOUT, 1);
    tracef("cancel-queued", "first_inline=%u other_inline=%u",
        state.first_calls, state.other_calls);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("cancel-after", "loop_result=%d first_calls=%u other_calls=%u delete_other=%d",
        loop_result, state.first_calls, state.other_calls,
        state.delete_result);

cleanup:
    if (event_initialized(&first))
        (void)event_del(&first);
    if (event_initialized(&other))
        (void)event_del(&other);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct rearm_state {
    struct event *event;
    struct timeval zero;
    unsigned calls;
    int rearm_result;
};

static void
rearm_callback(evutil_socket_t fd, short what, void *argument)
{
    struct rearm_state *state = argument;

    (void)fd;
    state->calls++;
    state->rearm_result = 0;
    if (state->calls < 3)
        state->rearm_result = event_add(state->event, &state->zero);
    tracef("self-rearm-callback",
        "call=%u timeout=%d rearm_attempted=%d rearm_result=%d",
        state->calls, (what & EV_TIMEOUT) != 0, state->calls < 3,
        state->rearm_result);
}

struct once_state {
    unsigned calls;
};

static void
once_callback(evutil_socket_t fd, short what, void *argument)
{
    struct once_state *state = argument;

    (void)fd;
    state->calls++;
    tracef("event-once-callback", "call=%u timeout=%d", state->calls,
        (what & EV_TIMEOUT) != 0);
}

static int
probe_turn_boundaries(void)
{
    struct event_base *base = NULL;
    struct event timer = {0};
    struct rearm_state rearm = { .event = &timer, .zero = {0, 0} };
    struct once_state once = {0};
    unsigned turn;
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "turns", "could not create event base");
    event_set(&timer, -1, 0, rearm_callback, &rearm);
    REQUIRE(event_add(&timer, &rearm.zero) == 0, "turns",
        "initial timer add failed");
    for (turn = 1; turn <= 3; turn++) {
        loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
        tracef("self-rearm-turn",
            "turn=%u loop_result=%d calls_after=%u pending_timeout=%d",
            turn, loop_result, rearm.calls,
            event_pending(&timer, EV_TIMEOUT, NULL));
    }

    REQUIRE(event_once(-1, EV_TIMEOUT, once_callback, &once, &rearm.zero) == 0,
        "event-once", "event_once failed");
    tracef("event-once-queued", "calls_inline=%u", once.calls);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("event-once-after", "loop_result=%d calls=%u", loop_result,
        once.calls);

cleanup:
    if (event_initialized(&timer))
        (void)event_del(&timer);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct write_state {
    const char *phase;
    unsigned write_calls;
    unsigned event_calls;
    int callback_error;
};

static void
empty_write_callback(struct bufferevent *bev, void *argument)
{
    struct write_state *state = argument;
    int disable_result;

    state->write_calls++;
    disable_result = bufferevent_disable(bev, EV_WRITE);
    if (disable_result != 0)
        state->callback_error = 1;
    tracef("bufferevent-write-callback",
        "phase=%s call=%u output_len=%zu disable_write=%d", state->phase,
        state->write_calls, evbuffer_get_length(bufferevent_get_output(bev)),
        disable_result);
}

static void
write_event_callback(struct bufferevent *bev, short what, void *argument)
{
    struct write_state *state = argument;

    (void)bev;
    state->event_calls++;
    tracef("bufferevent-write-event",
        "phase=%s call=%u reading=%d writing=%d eof=%d error=%d timeout=%d",
        state->phase, state->event_calls, (what & BEV_EVENT_READING) != 0,
        (what & BEV_EVENT_WRITING) != 0, (what & BEV_EVENT_EOF) != 0,
        (what & BEV_EVENT_ERROR) != 0, (what & BEV_EVENT_TIMEOUT) != 0);
}

static int
probe_bufferevent_write(void)
{
    struct event_base *base = NULL;
    struct bufferevent *bev = NULL;
    struct write_state state = { .phase = "empty-enable" };
    int sockets[2] = {-1, -1};
    unsigned turn;
    unsigned char received[16];
    ssize_t received_length;
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "bev-write", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "bev-write",
        "socketpair setup failed");
    bev = bufferevent_new(sockets[0], NULL, empty_write_callback,
        write_event_callback, &state);
    REQUIRE(bev != NULL, "bev-write", "bufferevent_new returned NULL");
    bufferevent_setwatermark(bev, EV_WRITE, 2, 0);

    REQUIRE(bufferevent_enable(bev, EV_WRITE) == 0, "bev-write-empty",
        "enable write failed");
    tracef("bufferevent-empty-enable", "calls_inline=%u output_len=%zu",
        state.write_calls,
        evbuffer_get_length(bufferevent_get_output(bev)));
    for (turn = 1; turn <= 2; turn++) {
        loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
        tracef("bufferevent-empty-turn", "turn=%u loop_result=%d calls=%u",
            turn, loop_result, state.write_calls);
    }

    state.phase = "write-low";
    REQUIRE(bufferevent_write(bev, "data", 4) == 0, "bev-write-data",
        "bufferevent_write failed");
    REQUIRE(bufferevent_enable(bev, EV_WRITE) == 0, "bev-write-data",
        "second enable write failed");
    tracef("bufferevent-write-queued", "calls_inline=%u output_len=%zu",
        state.write_calls,
        evbuffer_get_length(bufferevent_get_output(bev)));
    for (turn = 1; turn <= 2; turn++) {
        loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
        tracef("bufferevent-write-turn",
            "turn=%u loop_result=%d calls=%u output_len=%zu", turn,
            loop_result, state.write_calls,
            evbuffer_get_length(bufferevent_get_output(bev)));
    }
    received_length = recv(sockets[1], received, sizeof received, 0);
    REQUIRE(received_length >= 0, "bev-write-recv", "recv failed");
    trace_bytes("bufferevent-peer-recv", "data", received,
        (size_t)received_length);
    REQUIRE(state.callback_error == 0, "bev-write-callback",
        "callback operation failed");

cleanup:
    if (bev != NULL)
        bufferevent_free(bev);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct read_watermark_state {
    struct event_base *base;
    unsigned read_calls;
    unsigned event_calls;
    int callback_result;
};

static void
watermark_read_callback(struct bufferevent *bev, void *argument)
{
    struct read_watermark_state *state = argument;
    struct evbuffer *input = bufferevent_get_input(bev);
    size_t length = evbuffer_get_length(input);

    state->read_calls++;
    if (state->read_calls == 1) {
        state->callback_result = event_base_loopbreak(state->base);
        tracef("read-watermark-callback",
            "call=%u input_len_before=%zu action=loopbreak result=%d",
            state->read_calls, length, state->callback_result);
        return;
    }
    state->callback_result = evbuffer_drain(input, length);
    tracef("read-watermark-callback",
        "call=%u input_len_before=%zu action=drain-all result=%d input_len_after=%zu",
        state->read_calls, length, state->callback_result,
        evbuffer_get_length(input));
}

static void
watermark_event_callback(struct bufferevent *bev, short what, void *argument)
{
    struct read_watermark_state *state = argument;

    (void)bev;
    state->event_calls++;
    tracef("read-watermark-event",
        "call=%u reading=%d writing=%d eof=%d error=%d", state->event_calls,
        (what & BEV_EVENT_READING) != 0, (what & BEV_EVENT_WRITING) != 0,
        (what & BEV_EVENT_EOF) != 0, (what & BEV_EVENT_ERROR) != 0);
}

static int
probe_read_watermarks(void)
{
    struct event_base *base = NULL;
    struct bufferevent *bev = NULL;
    struct read_watermark_state state = {0};
    unsigned char peeked[16];
    ssize_t peeked_length;
    struct evbuffer *input;
    int sockets[2] = {-1, -1};
    int result = 0;
    int loop_result;

    base = new_fixed_base();
    REQUIRE(base != NULL, "read-watermark", "could not create event base");
    state.base = base;
    REQUIRE(make_socketpair(sockets) == 0, "read-watermark",
        "socketpair setup failed");
    bev = bufferevent_new(sockets[0], watermark_read_callback, NULL,
        watermark_event_callback, &state);
    REQUIRE(bev != NULL, "read-watermark",
        "bufferevent_new returned NULL");
    input = bufferevent_get_input(bev);
    bufferevent_setwatermark(bev, EV_READ, 3, 5);
    REQUIRE(bufferevent_enable(bev, EV_READ) == 0, "read-watermark",
        "enable read failed");

    REQUIRE(write_exact(sockets[1], "ab", 2) == 0, "read-low",
        "peer write below low watermark failed");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("read-below-low",
        "loop_result=%d read_calls=%u input_len=%zu", loop_result,
        state.read_calls, evbuffer_get_length(input));

    REQUIRE(write_exact(sockets[1], "cdef", 4) == 0, "read-high",
        "peer write through high watermark failed");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("read-at-high", "loop_result=%d read_calls=%u input_len=%zu",
        loop_result, state.read_calls, evbuffer_get_length(input));

    REQUIRE(write_exact(sockets[1], "gh", 2) == 0, "read-paused",
        "peer write while high-water paused failed");
    peeked_length = recv(sockets[0], peeked, sizeof peeked,
        MSG_PEEK | MSG_DONTWAIT);
    REQUIRE(peeked_length >= 0, "read-paused", "MSG_PEEK failed");
    tracef("read-high-paused",
        "read_calls=%u input_len=%zu kernel_bytes_waiting=%zd",
        state.read_calls, evbuffer_get_length(input), peeked_length);

    REQUIRE(evbuffer_drain(input, 4) == 0, "read-drain",
        "input drain failed");
    tracef("read-drained", "read_calls=%u input_len=%zu", state.read_calls,
        evbuffer_get_length(input));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("read-resumed", "loop_result=%d read_calls=%u input_len=%zu",
        loop_result, state.read_calls, evbuffer_get_length(input));
    REQUIRE(state.callback_result == 0, "read-callback",
        "callback synchronization failed");

cleanup:
    if (bev != NULL)
        bufferevent_free(bev);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct io_state {
    const char *phase;
    char sequence[32];
    size_t sequence_length;
    unsigned read_calls;
    unsigned write_calls;
    unsigned event_calls;
};

static void
io_sequence_add(struct io_state *state, char marker)
{
    if (state->sequence_length + 1 < sizeof state->sequence) {
        state->sequence[state->sequence_length++] = marker;
        state->sequence[state->sequence_length] = '\0';
    }
}

static void
io_read_callback(struct bufferevent *bev, void *argument)
{
    struct io_state *state = argument;
    struct evbuffer *input = bufferevent_get_input(bev);
    size_t length = evbuffer_get_length(input);

    state->read_calls++;
    io_sequence_add(state, 'R');
    tracef("bufferevent-io-callback", "phase=%s kind=read call=%u bytes=%zu",
        state->phase, state->read_calls, length);
    (void)evbuffer_drain(input, length);
}

static void
io_write_callback(struct bufferevent *bev, void *argument)
{
    struct io_state *state = argument;

    state->write_calls++;
    io_sequence_add(state, 'W');
    tracef("bufferevent-io-callback",
        "phase=%s kind=write call=%u output_len=%zu", state->phase,
        state->write_calls,
        evbuffer_get_length(bufferevent_get_output(bev)));
    (void)bufferevent_disable(bev, EV_WRITE);
}

static void
io_event_callback(struct bufferevent *bev, short what, void *argument)
{
    struct io_state *state = argument;
    char marker = (what & BEV_EVENT_ERROR) != 0 ? 'X' :
        ((what & BEV_EVENT_EOF) != 0 ? 'F' : 'E');

    (void)bev;
    state->event_calls++;
    io_sequence_add(state, marker);
    tracef("bufferevent-io-callback",
        "phase=%s kind=event call=%u reading=%d writing=%d eof=%d error=%d timeout=%d",
        state->phase, state->event_calls, (what & BEV_EVENT_READING) != 0,
        (what & BEV_EVENT_WRITING) != 0, (what & BEV_EVENT_EOF) != 0,
        (what & BEV_EVENT_ERROR) != 0, (what & BEV_EVENT_TIMEOUT) != 0);
}

static void
drain_nonblocking_fd(int fd)
{
    unsigned char buffer[16384];

    for (;;) {
        ssize_t n = recv(fd, buffer, sizeof buffer, 0);

        if (n > 0)
            continue;
        if (n < 0 && errno == EINTR)
            continue;
        break;
    }
}

static int
probe_bufferevent_io(void)
{
    struct event_base *base = NULL;
    struct bufferevent *bev = NULL;
    struct io_state state = { .phase = "partial-write" };
    struct evbuffer *output;
    int sockets[2] = {-1, -1};
    unsigned char *payload = NULL;
    size_t initial_length = 262144;
    size_t remaining;
    unsigned turn;
    int send_buffer = 4096;
    int result = 0;

    base = new_fixed_base();
    REQUIRE(base != NULL, "bev-io", "could not create event base");
    REQUIRE(signal(SIGPIPE, SIG_IGN) != SIG_ERR, "bev-io",
        "could not ignore SIGPIPE");

    REQUIRE(make_socketpair(sockets) == 0, "partial-write",
        "socketpair setup failed");
    REQUIRE(setsockopt(sockets[0], SOL_SOCKET, SO_SNDBUF, &send_buffer,
        sizeof send_buffer) == 0, "partial-write", "setsockopt failed");
    payload = malloc(initial_length);
    REQUIRE(payload != NULL, "partial-write", "payload allocation failed");
    memset(payload, 'p', initial_length);
    bev = bufferevent_new(sockets[0], NULL, io_write_callback,
        io_event_callback, &state);
    REQUIRE(bev != NULL, "partial-write", "bufferevent_new returned NULL");
    bufferevent_setwatermark(bev, EV_WRITE, 0, 0);
    REQUIRE(bufferevent_write(bev, payload, initial_length) == 0,
        "partial-write", "bufferevent_write failed");
    REQUIRE(bufferevent_enable(bev, EV_WRITE) == 0, "partial-write",
        "enable write failed");
    (void)event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    output = bufferevent_get_output(bev);
    remaining = evbuffer_get_length(output);
    tracef("partial-write",
        "some_sent=%d some_pending=%d write_calls=%u event_calls=%u",
        remaining < initial_length, remaining > 0, state.write_calls,
        state.event_calls);
    for (turn = 0; turn < 128 && evbuffer_get_length(output) != 0; turn++) {
        drain_nonblocking_fd(sockets[1]);
        (void)event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    }
    drain_nonblocking_fd(sockets[1]);
    tracef("partial-write-drained",
        "output_empty=%d write_calls=%u event_calls=%u",
        evbuffer_get_length(output) == 0, state.write_calls,
        state.event_calls);
    bufferevent_free(bev);
    bev = NULL;
    close_socketpair(sockets);
    free(payload);
    payload = NULL;

    memset(&state, 0, sizeof state);
    state.phase = "read-eof";
    REQUIRE(make_socketpair(sockets) == 0, "read-eof",
        "socketpair setup failed");
    bev = bufferevent_new(sockets[0], io_read_callback, NULL,
        io_event_callback, &state);
    REQUIRE(bev != NULL, "read-eof", "bufferevent_new returned NULL");
    REQUIRE(bufferevent_enable(bev, EV_READ) == 0, "read-eof",
        "enable read failed");
    REQUIRE(write_exact(sockets[1], "xy", 2) == 0, "read-eof",
        "peer write failed");
    REQUIRE(shutdown(sockets[1], SHUT_WR) == 0, "read-eof",
        "peer shutdown failed");
    for (turn = 0; turn < 4; turn++)
        (void)event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("read-eof-order",
        "sequence=%s read_calls=%u event_calls=%u input_len=%zu",
        state.sequence, state.read_calls, state.event_calls,
        evbuffer_get_length(bufferevent_get_input(bev)));
    bufferevent_free(bev);
    bev = NULL;
    close_socketpair(sockets);

    memset(&state, 0, sizeof state);
    state.phase = "write-error";
    REQUIRE(make_socketpair(sockets) == 0, "write-error",
        "socketpair setup failed");
    bev = bufferevent_new(sockets[0], NULL, io_write_callback,
        io_event_callback, &state);
    REQUIRE(bev != NULL, "write-error", "bufferevent_new returned NULL");
    close(sockets[1]);
    sockets[1] = -1;
    REQUIRE(bufferevent_write(bev, "z", 1) == 0, "write-error",
        "bufferevent_write failed");
    REQUIRE(bufferevent_enable(bev, EV_WRITE) == 0, "write-error",
        "enable write failed");
    for (turn = 0; turn < 4; turn++)
        (void)event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("write-error-order",
        "sequence=%s write_calls=%u event_calls=%u output_nonempty=%d",
        state.sequence, state.write_calls, state.event_calls,
        evbuffer_get_length(bufferevent_get_output(bev)) != 0);

cleanup:
    if (bev != NULL)
        bufferevent_free(bev);
    close_socketpair(sockets);
    free(payload);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static void
trace_readln(struct evbuffer *buffer, enum evbuffer_eol_style style,
    const char *stage)
{
    size_t length = 0;
    char *line = evbuffer_readln(buffer, &length, style);

    if (line == NULL) {
        tracef(stage, "line=none remaining=%zu", evbuffer_get_length(buffer));
        return;
    }
    trace_bytes(stage, "line", (const unsigned char *)line, length);
    free(line);
}

static int
probe_evbuffer_readln(void)
{
    struct evbuffer *buffer = NULL;
    const unsigned char nul_fragment[] = {0, 'b', 0, 'z'};
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-any", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r", 2) == 0, "readln-any",
        "first fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_ANY, "readln-any-fragment-1");
    REQUIRE(evbuffer_add(buffer, "\nb", 2) == 0, "readln-any",
        "second fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_ANY, "readln-any-fragment-2");
    trace_readln(buffer, EVBUFFER_EOL_ANY, "readln-any-partial");
    evbuffer_free(buffer);
    buffer = NULL;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-crlf", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r", 2) == 0, "readln-crlf",
        "first fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-fragment-1");
    REQUIRE(evbuffer_add(buffer, "\nb\nrest", 7) == 0, "readln-crlf",
        "second fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-line-1");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-line-2");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-partial");
    evbuffer_free(buffer);
    buffer = NULL;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-strict", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r", 2) == 0, "readln-strict",
        "first fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_CRLF_STRICT,
        "readln-strict-fragment-1");
    REQUIRE(evbuffer_add(buffer, "\nb\nc\r\nrest", 10) == 0,
        "readln-strict", "second fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_CRLF_STRICT, "readln-strict-line-1");
    trace_readln(buffer, EVBUFFER_EOL_CRLF_STRICT, "readln-strict-line-2");
    trace_readln(buffer, EVBUFFER_EOL_CRLF_STRICT, "readln-strict-partial");
    evbuffer_free(buffer);
    buffer = NULL;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-lf", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r", 2) == 0, "readln-lf",
        "first fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_LF, "readln-lf-fragment-1");
    REQUIRE(evbuffer_add(buffer, "\nb\nrest", 7) == 0, "readln-lf",
        "second fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_LF, "readln-lf-line-1");
    trace_readln(buffer, EVBUFFER_EOL_LF, "readln-lf-line-2");
    trace_readln(buffer, EVBUFFER_EOL_LF, "readln-lf-partial");
    evbuffer_free(buffer);
    buffer = NULL;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-nul", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a", 1) == 0, "readln-nul",
        "first fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_NUL, "readln-nul-fragment-1");
    REQUIRE(evbuffer_add(buffer, nul_fragment, sizeof nul_fragment) == 0,
        "readln-nul", "second fragment add failed");
    trace_readln(buffer, EVBUFFER_EOL_NUL, "readln-nul-line-1");
    trace_readln(buffer, EVBUFFER_EOL_NUL, "readln-nul-line-2");
    trace_readln(buffer, EVBUFFER_EOL_NUL, "readln-nul-partial");

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_evbuffer_ops(void)
{
    struct event_base *base = NULL;
    struct evbuffer *buffer = NULL;
    struct evbuffer *source = NULL;
    struct bufferevent *bev = NULL;
    int sockets[2] = {-1, -1};
    unsigned char peer_data[16];
    unsigned char *pulled;
    ssize_t peer_length;
    int io_result;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "buffer-ops", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, NULL, 0) == 0, "buffer-append",
        "zero-length append failed");
    REQUIRE(evbuffer_add(buffer, "abcdef", 6) == 0, "buffer-append",
        "append failed");
    tracef("buffer-append", "after_zero_and_data=%zu",
        evbuffer_get_length(buffer));

    REQUIRE(make_socketpair(sockets) == 0, "buffer-partial-io",
        "socketpair setup failed");
    io_result = evbuffer_write_atmost(buffer, sockets[0], 3);
    REQUIRE(io_result >= 0, "buffer-partial-write",
        "evbuffer_write_atmost failed");
    peer_length = recv(sockets[1], peer_data, sizeof peer_data, 0);
    REQUIRE(peer_length >= 0, "buffer-partial-write", "peer recv failed");
    tracef("buffer-partial-write", "write_result=%d remaining=%zu",
        io_result, evbuffer_get_length(buffer));
    trace_bytes("buffer-partial-write-peer", "data", peer_data,
        (size_t)peer_length);

    REQUIRE(write_exact(sockets[1], "uvwxyz", 6) == 0,
        "buffer-partial-read", "peer write failed");
    io_result = evbuffer_read(buffer, sockets[0], 2);
    REQUIRE(io_result >= 0, "buffer-partial-read", "evbuffer_read failed");
    tracef("buffer-partial-read", "read_result=%d combined_len=%zu",
        io_result, evbuffer_get_length(buffer));
    pulled = evbuffer_pullup(buffer, -1);
    REQUIRE(pulled != NULL, "buffer-pullup", "evbuffer_pullup failed");
    trace_bytes("buffer-pullup", "data", pulled,
        evbuffer_get_length(buffer));
    REQUIRE(evbuffer_drain(buffer, 9999) == 0, "buffer-drain",
        "overlength drain failed");
    tracef("buffer-drain-overlength", "remaining=%zu",
        evbuffer_get_length(buffer));
    close_socketpair(sockets);

    base = new_fixed_base();
    REQUIRE(base != NULL, "write-buffer", "could not create event base");
    REQUIRE(make_socketpair(sockets) == 0, "write-buffer",
        "socketpair setup failed");
    bev = bufferevent_new(sockets[0], NULL, NULL, NULL, NULL);
    REQUIRE(bev != NULL, "write-buffer", "bufferevent_new returned NULL");
    source = evbuffer_new();
    REQUIRE(source != NULL, "write-buffer", "source evbuffer_new failed");
    REQUIRE(evbuffer_add(source, "move", 4) == 0, "write-buffer",
        "source append failed");
    io_result = bufferevent_write_buffer(bev, source);
    tracef("write-buffer-consumption",
        "result=%d source_len=%zu output_len=%zu", io_result,
        evbuffer_get_length(source),
        evbuffer_get_length(bufferevent_get_output(bev)));

cleanup:
    if (source != NULL)
        evbuffer_free(source);
    if (bev != NULL)
        bufferevent_free(bev);
    close_socketpair(sockets);
    if (base != NULL)
        event_base_free(base);
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

struct signal_delivery_state {
    const char *phase;
    unsigned phase_calls;
    unsigned total_calls;
    bool logging_enabled;
    int callback_error;
};

static void
signal_delivery_callback(evutil_socket_t fd, short what, void *argument)
{
    struct signal_delivery_state *state = argument;

    state->phase_calls++;
    state->total_calls++;
    state->logging_enabled = !state->logging_enabled;
    if (fd != SIGUSR2 || (what & EV_SIGNAL) == 0)
        state->callback_error = 1;
    tracef("signal-delivery-callback",
        "phase=%s phase_call=%u total_call=%u signal=%d logging_enabled=%d",
        state->phase, state->phase_calls, state->total_calls,
        (what & EV_SIGNAL) != 0, state->logging_enabled);
}

static int
probe_signal_deliveries(void)
{
    struct event_base *base = NULL;
    struct event signal_event = {0};
    struct signal_delivery_state state = { .phase = "unblocked-batch" };
    sigset_t block_set;
    sigset_t original_mask;
    sigset_t pending_set;
    int mask_blocked = 0;
    int pending_usr2;
    int result = 0;
    int loop_result;

    REQUIRE(sigprocmask(SIG_SETMASK, NULL, &original_mask) == 0,
        "signal-mask", "could not read initial signal mask");
    REQUIRE(sigismember(&original_mask, SIGUSR2) == 0, "signal-mask",
        "SIGUSR2 unexpectedly blocked at probe start");
    base = new_fixed_base();
    REQUIRE(base != NULL, "signal-deliveries", "could not create event base");
    event_set(&signal_event, SIGUSR2, EV_SIGNAL | EV_PERSIST,
        signal_delivery_callback, &state);
    REQUIRE(event_add(&signal_event, NULL) == 0, "signal-add",
        "could not add SIGUSR2 event");

    REQUIRE(raise(SIGUSR2) == 0, "signal-unblocked-batch",
        "first raise failed");
    REQUIRE(raise(SIGUSR2) == 0, "signal-unblocked-batch",
        "second raise failed");
    REQUIRE(raise(SIGUSR2) == 0, "signal-unblocked-batch",
        "third raise failed");
    tracef("signal-unblocked-before-dispatch",
        "raises=3 calls_inline=%u pending_signal=%d", state.total_calls,
        event_pending(&signal_event, EV_SIGNAL, NULL));
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("signal-unblocked-after-dispatch",
        "loop_result=%d phase_calls=%u total_calls=%u logging_enabled=%d",
        loop_result, state.phase_calls, state.total_calls,
        state.logging_enabled);
    REQUIRE(state.phase_calls == 3 && state.total_calls == 3,
        "signal-unblocked-batch", "three delivered signals were not counted");
    REQUIRE(state.callback_error == 0, "signal-unblocked-batch",
        "callback received an unexpected fd or event mask");

    state.phase = "blocked-coalesced";
    state.phase_calls = 0;
    REQUIRE(sigemptyset(&block_set) == 0, "signal-block",
        "sigemptyset failed");
    REQUIRE(sigaddset(&block_set, SIGUSR2) == 0, "signal-block",
        "sigaddset failed");
    REQUIRE(sigprocmask(SIG_BLOCK, &block_set, NULL) == 0, "signal-block",
        "could not block SIGUSR2");
    mask_blocked = 1;
    REQUIRE(raise(SIGUSR2) == 0, "signal-blocked-batch",
        "first blocked raise failed");
    REQUIRE(raise(SIGUSR2) == 0, "signal-blocked-batch",
        "second blocked raise failed");
    REQUIRE(raise(SIGUSR2) == 0, "signal-blocked-batch",
        "third blocked raise failed");
    REQUIRE(sigpending(&pending_set) == 0, "signal-blocked-batch",
        "sigpending failed");
    pending_usr2 = sigismember(&pending_set, SIGUSR2);
    REQUIRE(pending_usr2 >= 0, "signal-blocked-batch",
        "sigismember failed");
    tracef("signal-blocked-before-unblock",
        "raises=3 os_pending=%d calls_inline=%u total_calls=%u",
        pending_usr2, state.phase_calls, state.total_calls);
    REQUIRE(pending_usr2 == 1 && state.phase_calls == 0,
        "signal-blocked-batch", "blocked SIGUSR2 was not pending once");

    REQUIRE(sigprocmask(SIG_SETMASK, &original_mask, NULL) == 0,
        "signal-unblock", "could not restore signal mask");
    mask_blocked = 0;
    REQUIRE(sigpending(&pending_set) == 0, "signal-unblock",
        "sigpending after unblock failed");
    pending_usr2 = sigismember(&pending_set, SIGUSR2);
    REQUIRE(pending_usr2 >= 0, "signal-unblock", "sigismember failed");
    tracef("signal-blocked-after-unblock",
        "os_pending=%d calls_inline=%u total_calls=%u", pending_usr2,
        state.phase_calls, state.total_calls);
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("signal-coalesced-after-dispatch",
        "loop_result=%d phase_calls=%u total_calls=%u logging_enabled=%d",
        loop_result, state.phase_calls, state.total_calls,
        state.logging_enabled);
    REQUIRE(state.phase_calls == 1 && state.total_calls == 4,
        "signal-blocked-batch", "blocked standard signals did not coalesce");
    REQUIRE(state.callback_error == 0, "signal-blocked-batch",
        "callback received an unexpected fd or event mask");

    state.phase = "successive-turn-1";
    state.phase_calls = 0;
    REQUIRE(raise(SIGUSR2) == 0, "signal-successive-turn-1",
        "raise failed");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("signal-successive-after-dispatch",
        "turn=1 loop_result=%d phase_calls=%u total_calls=%u logging_enabled=%d",
        loop_result, state.phase_calls, state.total_calls,
        state.logging_enabled);
    REQUIRE(state.phase_calls == 1 && state.total_calls == 5,
        "signal-successive-turn-1", "first dispatch turn count mismatch");

    state.phase = "successive-turn-2";
    state.phase_calls = 0;
    REQUIRE(raise(SIGUSR2) == 0, "signal-successive-turn-2",
        "raise failed");
    loop_result = event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK);
    tracef("signal-successive-after-dispatch",
        "turn=2 loop_result=%d phase_calls=%u total_calls=%u logging_enabled=%d",
        loop_result, state.phase_calls, state.total_calls,
        state.logging_enabled);
    REQUIRE(state.phase_calls == 1 && state.total_calls == 6,
        "signal-successive-turn-2", "second dispatch turn count mismatch");
    REQUIRE(state.callback_error == 0, "signal-successive-turn-2",
        "callback received an unexpected fd or event mask");

cleanup:
    if (mask_blocked)
        (void)sigprocmask(SIG_SETMASK, &original_mask, NULL);
    if (event_initialized(&signal_event))
        (void)event_del(&signal_event);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct probe_case {
    const char *name;
    int (*run)(void);
};

static const struct probe_case probe_cases[] = {
    { "event-state", probe_event_state },
    { "event-active", probe_event_active },
    { "cancel-queued", probe_cancel_queued },
    { "turn-boundaries", probe_turn_boundaries },
    { "bufferevent-write", probe_bufferevent_write },
    { "read-watermarks", probe_read_watermarks },
    { "bufferevent-io", probe_bufferevent_io },
    { "evbuffer-readln", probe_evbuffer_readln },
    { "evbuffer-ops", probe_evbuffer_ops },
    { "signal-deliveries", probe_signal_deliveries },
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
        fprintf(stderr, "usage: event_contract CASE\n");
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
