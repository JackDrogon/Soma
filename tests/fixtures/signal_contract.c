#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <signal.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <event2/event.h>

_Static_assert(LIBEVENT_VERSION_NUMBER == 0x02010d00,
    "signal_contract.c requires libevent 2.1.13 headers");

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
    base = event_base_new();
    saved_errno = errno;
    if (unsetenv("EVENT_NOEPOLL") != 0 && base != NULL) {
        event_base_free(base);
        failf("base", "unsetenv EVENT_NOEPOLL failed");
        return NULL;
    }
    errno = saved_errno;
    if (base == NULL) {
        failf("base", "event_base_new returned NULL");
        return NULL;
    }
    tracef("base", "method=%s", event_base_get_method(base));
    if (strcmp(event_base_get_method(base), "poll") != 0) {
        event_base_free(base);
        errno = 0;
        failf("base", "expected poll backend");
        return NULL;
    }
    return base;
}

enum callback_action {
    ACTION_NONE,
    ACTION_DELETE,
    ACTION_REARM,
    ACTION_RELEASE,
};

struct signal_state {
    const char *phase;
    char sequence[64];
    size_t sequence_length;
    unsigned total_calls;
    int callback_error;
};

struct signal_watcher {
    struct signal_state *state;
    struct event *event;
    const char *name;
    char marker;
    int signum;
    enum callback_action action;
    unsigned phase_calls;
    unsigned total_calls;
};

static const char *
action_name(enum callback_action action)
{
    switch (action) {
    case ACTION_NONE:
        return "none";
    case ACTION_DELETE:
        return "delete";
    case ACTION_REARM:
        return "rearm";
    case ACTION_RELEASE:
        return "release";
    }
    return "invalid";
}

static void
sequence_reset(struct signal_state *state, const char *phase)
{
    state->phase = phase;
    state->sequence_length = 0;
    state->sequence[0] = '\0';
}

static void
sequence_add(struct signal_state *state, char marker)
{
    if (state->sequence_length + 1 >= sizeof state->sequence) {
        state->callback_error = 1;
        return;
    }
    state->sequence[state->sequence_length++] = marker;
    state->sequence[state->sequence_length] = '\0';
}

static void
signal_callback(evutil_socket_t fd, short what, void *argument)
{
    struct signal_watcher *watcher = argument;
    struct signal_state *state = watcher->state;
    int attempted = 0;
    int delete_result = -99;
    int add_result = -99;
    int pending_signal;

    watcher->phase_calls++;
    watcher->total_calls++;
    state->total_calls++;
    sequence_add(state, watcher->marker);
    if (fd != watcher->signum || (what & EV_SIGNAL) == 0)
        state->callback_error = 1;

    if (watcher->total_calls == 1 && watcher->action != ACTION_NONE) {
        attempted = 1;
        if (watcher->action == ACTION_DELETE ||
            watcher->action == ACTION_REARM)
            delete_result = event_del(watcher->event);
        if (watcher->action == ACTION_REARM)
            add_result = event_add(watcher->event, NULL);
        if (watcher->action == ACTION_RELEASE) {
            event_free(watcher->event);
            watcher->event = NULL;
        }
    }
    pending_signal = watcher->event == NULL ? 0 :
        event_pending(watcher->event, EV_SIGNAL, NULL);
    tracef("signal-callback",
        "phase=%s name=%s signum=%d phase_call=%u total_call=%u action=%s attempted=%d delete_result=%d add_result=%d pending_signal=%d sequence=%s",
        state->phase, watcher->name, watcher->signum, watcher->phase_calls,
        watcher->total_calls, action_name(watcher->action), attempted,
        delete_result, add_result, pending_signal, state->sequence);
}

static int
watcher_add(struct event_base *base, struct signal_watcher *watcher,
    struct signal_state *state, const char *name, char marker, int signum,
    enum callback_action action)
{
    memset(watcher, 0, sizeof *watcher);
    watcher->state = state;
    watcher->name = name;
    watcher->marker = marker;
    watcher->signum = signum;
    watcher->action = action;
    watcher->event = event_new(base, signum, EV_SIGNAL | EV_PERSIST,
        signal_callback, watcher);
    if (watcher->event == NULL)
        return -1;
    if (event_add(watcher->event, NULL) != 0) {
        event_free(watcher->event);
        watcher->event = NULL;
        return -1;
    }
    return 0;
}

static void
watcher_free(struct signal_watcher *watcher)
{
    if (watcher->event != NULL) {
        event_free(watcher->event);
        watcher->event = NULL;
    }
}

static int
raise_all(const int *signals, size_t count)
{
    size_t i;

    for (i = 0; i < count; i++) {
        if (raise(signals[i]) != 0)
            return -1;
    }
    return 0;
}

static int
probe_mixed_order(void)
{
    static const int raise_order[] = {
        SIGWINCH, SIGUSR2, SIGTERM, SIGHUP,
        SIGCONT, SIGUSR1, SIGCHLD, SIGINT,
    };
    struct event_base *base = NULL;
    struct signal_state state = {0};
    struct signal_watcher watchers[8];
    int loop_result;
    int result = 0;
    size_t added = 0;
    size_t i;

    memset(watchers, 0, sizeof watchers);
    sequence_reset(&state, "mixed-order");
    base = new_fixed_base();
    REQUIRE(base != NULL, "mixed-order", "could not create event base");

#define ADD_ROLE(index, role_name, role_marker, role_signum) do { \
    REQUIRE(watcher_add(base, &watchers[(index)], &state, (role_name), \
        (role_marker), (role_signum), ACTION_NONE) == 0, "mixed-order", \
        "could not add %s watcher", (role_name)); \
    added++; \
} while (0)
    ADD_ROLE(0, "INT", 'I', SIGINT);
    ADD_ROLE(1, "HUP", 'H', SIGHUP);
    ADD_ROLE(2, "CHLD", 'C', SIGCHLD);
    ADD_ROLE(3, "CONT", 'O', SIGCONT);
    ADD_ROLE(4, "TERM", 'T', SIGTERM);
    ADD_ROLE(5, "USR1", '1', SIGUSR1);
    ADD_ROLE(6, "USR2", '2', SIGUSR2);
    ADD_ROLE(7, "WINCH", 'W', SIGWINCH);
#undef ADD_ROLE

    tracef("mixed-order-registration",
        "sequence=IHCOT12W signums=%d,%d,%d,%d,%d,%d,%d,%d",
        SIGINT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2,
        SIGWINCH);
    REQUIRE(raise_all(raise_order,
        sizeof raise_order / sizeof raise_order[0]) == 0,
        "mixed-order-raise", "real signal raise failed");
    tracef("mixed-order-before-dispatch",
        "raise_sequence=W2THO1CI callbacks_inline=%u sequence=%s",
        state.total_calls, state.sequence);
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "mixed-order-dispatch", "event loop failed");
    tracef("mixed-order-after-dispatch",
        "loop_result=%d dispatch_sequence=%s total_calls=%u",
        loop_result, state.sequence, state.total_calls);
    REQUIRE(strcmp(state.sequence, "HI12TCOW") == 0 &&
        state.total_calls == 8 && state.callback_error == 0,
        "mixed-order-dispatch", "unexpected mixed signal dispatch order");

cleanup:
    for (i = 0; i < added; i++)
        watcher_free(&watchers[i]);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static void
reset_phase_calls(struct signal_watcher *watchers, size_t count)
{
    size_t i;

    for (i = 0; i < count; i++)
        watchers[i].phase_calls = 0;
}

static int
probe_count_and_coalescing(void)
{
    static const int deliveries[] = {
        SIGUSR2, SIGTERM, SIGUSR2, SIGUSR1, SIGUSR2, SIGUSR1,
    };
    struct event_base *base = NULL;
    struct signal_state state = {0};
    struct signal_watcher watchers[3];
    sigset_t blocked;
    sigset_t original_mask;
    sigset_t pending;
    int mask_blocked = 0;
    int pending_usr1;
    int pending_usr2;
    int pending_term;
    int loop_result;
    int result = 0;
    size_t added = 0;
    size_t i;

    memset(watchers, 0, sizeof watchers);
    REQUIRE(sigprocmask(SIG_SETMASK, NULL, &original_mask) == 0,
        "signal-mask", "could not read initial signal mask");
    REQUIRE(sigismember(&original_mask, SIGUSR1) == 0 &&
        sigismember(&original_mask, SIGUSR2) == 0 &&
        sigismember(&original_mask, SIGTERM) == 0,
        "signal-mask", "probe signals unexpectedly blocked at startup");

    sequence_reset(&state, "completed-deliveries");
    base = new_fixed_base();
    REQUIRE(base != NULL, "count", "could not create event base");
    REQUIRE(watcher_add(base, &watchers[0], &state, "TERM", 'T', SIGTERM,
        ACTION_NONE) == 0, "count", "could not add TERM watcher");
    added++;
    REQUIRE(watcher_add(base, &watchers[1], &state, "USR2", '2', SIGUSR2,
        ACTION_NONE) == 0, "count", "could not add USR2 watcher");
    added++;
    REQUIRE(watcher_add(base, &watchers[2], &state, "USR1", '1', SIGUSR1,
        ACTION_NONE) == 0, "count", "could not add USR1 watcher");
    added++;
    tracef("count-registration", "sequence=T21 signums=%d,%d,%d",
        SIGTERM, SIGUSR2, SIGUSR1);

    REQUIRE(raise_all(deliveries,
        sizeof deliveries / sizeof deliveries[0]) == 0,
        "completed-deliveries", "real signal raise failed");
    tracef("completed-before-dispatch",
        "raise_sequence=2T2121 raises=6 callbacks_inline=%u sequence=%s",
        state.total_calls, state.sequence);
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "completed-dispatch", "event loop failed");
    tracef("completed-after-dispatch",
        "loop_result=%d dispatch_sequence=%s usr1_calls=%u usr2_calls=%u term_calls=%u total_calls=%u",
        loop_result, state.sequence, watchers[2].phase_calls,
        watchers[1].phase_calls, watchers[0].phase_calls, state.total_calls);
    REQUIRE(strcmp(state.sequence, "11222T") == 0 &&
        watchers[2].phase_calls == 2 && watchers[1].phase_calls == 3 &&
        watchers[0].phase_calls == 1 && state.callback_error == 0,
        "completed-dispatch", "completed deliveries were not counted");

    sequence_reset(&state, "blocked-coalesced");
    reset_phase_calls(watchers, 3);
    REQUIRE(sigemptyset(&blocked) == 0, "blocked-coalesced",
        "sigemptyset failed");
    REQUIRE(sigaddset(&blocked, SIGUSR1) == 0 &&
        sigaddset(&blocked, SIGUSR2) == 0 &&
        sigaddset(&blocked, SIGTERM) == 0,
        "blocked-coalesced", "sigaddset failed");
    REQUIRE(sigprocmask(SIG_BLOCK, &blocked, NULL) == 0,
        "blocked-coalesced", "could not block probe signals");
    mask_blocked = 1;
    REQUIRE(raise_all(deliveries,
        sizeof deliveries / sizeof deliveries[0]) == 0,
        "blocked-coalesced", "blocked real signal raise failed");
    REQUIRE(sigpending(&pending) == 0, "blocked-coalesced",
        "sigpending failed");
    pending_usr1 = sigismember(&pending, SIGUSR1);
    pending_usr2 = sigismember(&pending, SIGUSR2);
    pending_term = sigismember(&pending, SIGTERM);
    REQUIRE(pending_usr1 >= 0 && pending_usr2 >= 0 && pending_term >= 0,
        "blocked-coalesced", "sigismember failed");
    tracef("blocked-before-release",
        "raise_sequence=2T2121 raises=6 pending_usr1=%d pending_usr2=%d pending_term=%d callbacks_inline=%u total_calls=%u",
        pending_usr1, pending_usr2, pending_term, watchers[0].phase_calls +
        watchers[1].phase_calls + watchers[2].phase_calls, state.total_calls);
    REQUIRE(pending_usr1 == 1 && pending_usr2 == 1 && pending_term == 1,
        "blocked-coalesced", "blocked standard signals were not pending");

    REQUIRE(sigprocmask(SIG_SETMASK, &original_mask, NULL) == 0,
        "blocked-release", "could not restore signal mask");
    mask_blocked = 0;
    REQUIRE(sigpending(&pending) == 0, "blocked-release",
        "sigpending after release failed");
    pending_usr1 = sigismember(&pending, SIGUSR1);
    pending_usr2 = sigismember(&pending, SIGUSR2);
    pending_term = sigismember(&pending, SIGTERM);
    REQUIRE(pending_usr1 >= 0 && pending_usr2 >= 0 && pending_term >= 0,
        "blocked-release", "sigismember after release failed");
    tracef("blocked-after-release",
        "pending_usr1=%d pending_usr2=%d pending_term=%d callbacks_inline=%u total_calls=%u",
        pending_usr1, pending_usr2, pending_term, watchers[0].phase_calls +
        watchers[1].phase_calls + watchers[2].phase_calls, state.total_calls);
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "blocked-dispatch", "event loop failed");
    tracef("blocked-after-dispatch",
        "loop_result=%d dispatch_sequence=%s usr1_calls=%u usr2_calls=%u term_calls=%u total_calls=%u",
        loop_result, state.sequence, watchers[2].phase_calls,
        watchers[1].phase_calls, watchers[0].phase_calls, state.total_calls);
    REQUIRE(strcmp(state.sequence, "12T") == 0 &&
        watchers[2].phase_calls == 1 && watchers[1].phase_calls == 1 &&
        watchers[0].phase_calls == 1 && state.total_calls == 9 &&
        state.callback_error == 0, "blocked-dispatch",
        "blocked standard signals did not coalesce once per signum");

cleanup:
    if (mask_blocked)
        (void)sigprocmask(SIG_SETMASK, &original_mask, NULL);
    for (i = 0; i < added; i++)
        watcher_free(&watchers[i]);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_callback_delete(void)
{
    static const int deliveries[] = {SIGUSR1, SIGUSR1, SIGUSR1};
    struct event_base *base = NULL;
    struct signal_state state = {0};
    struct signal_watcher watcher = {0};
    int loop_result;
    int result = 0;

    sequence_reset(&state, "callback-delete");
    base = new_fixed_base();
    REQUIRE(base != NULL, "callback-delete", "could not create event base");
    REQUIRE(watcher_add(base, &watcher, &state, "USR1", '1', SIGUSR1,
        ACTION_DELETE) == 0, "callback-delete", "could not add watcher");
    REQUIRE(raise_all(deliveries,
        sizeof deliveries / sizeof deliveries[0]) == 0,
        "callback-delete", "real signal raise failed");
    tracef("callback-delete-before",
        "raises=3 callbacks_inline=%u pending_signal=%d", state.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "callback-delete", "event loop failed");
    tracef("callback-delete-after",
        "loop_result=%d sequence=%s calls=%u pending_signal=%d",
        loop_result, state.sequence, watcher.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    REQUIRE(strcmp(state.sequence, "1") == 0 && watcher.total_calls == 1 &&
        event_pending(watcher.event, EV_SIGNAL, NULL) == 0 &&
        state.callback_error == 0, "callback-delete",
        "event_del did not cancel remaining counted callbacks");

cleanup:
    watcher_free(&watcher);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_callback_rearm(void)
{
    static const int initial_deliveries[] = {SIGUSR2, SIGUSR2, SIGUSR2};
    struct event_base *base = NULL;
    struct signal_state state = {0};
    struct signal_watcher watcher = {0};
    int loop_result;
    int result = 0;

    sequence_reset(&state, "callback-rearm-old-generation");
    base = new_fixed_base();
    REQUIRE(base != NULL, "callback-rearm", "could not create event base");
    REQUIRE(watcher_add(base, &watcher, &state, "USR2", '2', SIGUSR2,
        ACTION_REARM) == 0, "callback-rearm", "could not add watcher");
    REQUIRE(raise_all(initial_deliveries,
        sizeof initial_deliveries / sizeof initial_deliveries[0]) == 0,
        "callback-rearm", "initial real signal raise failed");
    tracef("callback-rearm-before",
        "raises=3 callbacks_inline=%u pending_signal=%d", state.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "callback-rearm", "initial event loop failed");
    tracef("callback-rearm-after-old",
        "loop_result=%d sequence=%s calls=%u pending_signal=%d",
        loop_result, state.sequence, watcher.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    REQUIRE(strcmp(state.sequence, "2") == 0 && watcher.total_calls == 1 &&
        event_pending(watcher.event, EV_SIGNAL, NULL) == EV_SIGNAL,
        "callback-rearm", "rearm did not cancel the old callback count");

    sequence_reset(&state, "callback-rearm-new-generation");
    watcher.phase_calls = 0;
    REQUIRE(raise(SIGUSR2) == 0, "callback-rearm",
        "new generation real signal raise failed");
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "callback-rearm", "second event loop failed");
    tracef("callback-rearm-after-new",
        "loop_result=%d sequence=%s phase_calls=%u total_calls=%u pending_signal=%d",
        loop_result, state.sequence, watcher.phase_calls, watcher.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    REQUIRE(strcmp(state.sequence, "2") == 0 && watcher.phase_calls == 1 &&
        watcher.total_calls == 2 && state.callback_error == 0,
        "callback-rearm", "rearmed watcher missed the new delivery");

cleanup:
    watcher_free(&watcher);
    if (base != NULL)
        event_base_free(base);
    return result;
}

static int
probe_callback_release(void)
{
    static const int deliveries[] = {SIGTERM, SIGTERM, SIGTERM};
    struct event_base *base = NULL;
    struct signal_state state = {0};
    struct signal_watcher watcher = {0};
    int loop_result;
    int result = 0;

    sequence_reset(&state, "callback-release");
    base = new_fixed_base();
    REQUIRE(base != NULL, "callback-release", "could not create event base");
    REQUIRE(watcher_add(base, &watcher, &state, "TERM", 'T', SIGTERM,
        ACTION_RELEASE) == 0, "callback-release", "could not add watcher");
    REQUIRE(raise_all(deliveries,
        sizeof deliveries / sizeof deliveries[0]) == 0,
        "callback-release", "real signal raise failed");
    tracef("callback-release-before",
        "raises=3 callbacks_inline=%u pending_signal=%d", state.total_calls,
        event_pending(watcher.event, EV_SIGNAL, NULL));
    loop_result = event_base_loop(base, EVLOOP_ONCE | EVLOOP_NONBLOCK);
    REQUIRE(loop_result >= 0, "callback-release", "event loop failed");
    tracef("callback-release-after",
        "loop_result=%d sequence=%s calls=%u event_released=%d",
        loop_result, state.sequence, watcher.total_calls,
        watcher.event == NULL);
    REQUIRE(strcmp(state.sequence, "T") == 0 && watcher.total_calls == 1 &&
        watcher.event == NULL && state.callback_error == 0,
        "callback-release",
        "event_free did not cancel remaining counted callbacks");

cleanup:
    watcher_free(&watcher);
    if (base != NULL)
        event_base_free(base);
    return result;
}

struct probe_case {
    const char *name;
    int (*run)(void);
};

static const struct probe_case probe_cases[] = {
    { "mixed-order", probe_mixed_order },
    { "count-and-coalescing", probe_count_and_coalescing },
    { "callback-delete", probe_callback_delete },
    { "callback-rearm", probe_callback_rearm },
    { "callback-release", probe_callback_release },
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
        fprintf(stderr, "usage: signal_contract CASE\n");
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
