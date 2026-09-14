#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <event2/buffer.h>
#include <event2/event.h>

_Static_assert(LIBEVENT_VERSION_NUMBER == 0x02010d00,
    "buffer_contract.c requires libevent 2.1.13 headers");

static const char *current_case = "startup";
static int fail_next_malloc;
static unsigned allocator_malloc_calls;
static unsigned allocator_free_calls;
static unsigned allocator_failure_fired;
static unsigned caller_free_calls;

static void *
probe_malloc(size_t size)
{
    allocator_malloc_calls++;
    if (fail_next_malloc) {
        fail_next_malloc = 0;
        allocator_failure_fired++;
        errno = ENOMEM;
        return NULL;
    }
    return malloc(size);
}

static void *
probe_realloc(void *pointer, size_t size)
{
    return realloc(pointer, size);
}

static void
probe_free(void *pointer)
{
    allocator_free_calls++;
    free(pointer);
}

static void
caller_free(void *pointer)
{
    caller_free_calls++;
    free(pointer);
}

static void
reset_allocator_observation(void)
{
    fail_next_malloc = 0;
    allocator_malloc_calls = 0;
    allocator_free_calls = 0;
    allocator_failure_fired = 0;
    caller_free_calls = 0;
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

static void
trace_readln(struct evbuffer *buffer, enum evbuffer_eol_style style,
    const char *stage)
{
    size_t length = 0;
    char *line = evbuffer_readln(buffer, &length, style);

    if (line == NULL) {
        tracef(stage, "line=none n_read=%zu remaining=%zu", length,
            evbuffer_get_length(buffer));
        return;
    }
    trace_bytes(stage, "line", (const unsigned char *)line, length);
    free(line);
}

static int
probe_buffer_basics(void)
{
    static const unsigned char binary[] = {0x00, 0x01, 0xff, 0x7f};
    struct evbuffer *buffer = NULL;
    unsigned char *data;
    int zero_result;
    int append_result;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "buffer-new", "evbuffer_new failed");
    tracef("empty-buffer", "length=%zu", evbuffer_get_length(buffer));

    zero_result = evbuffer_add(buffer, NULL, 0);
    tracef("zero-append", "result=%d length=%zu", zero_result,
        evbuffer_get_length(buffer));
    REQUIRE(zero_result == 0, "zero-append", "zero append failed");

    append_result = evbuffer_add(buffer, binary, sizeof binary);
    REQUIRE(append_result == 0, "binary-append", "binary append failed");
    data = evbuffer_pullup(buffer, -1);
    REQUIRE(data != NULL, "binary-append", "full pullup failed");
    tracef("binary-append", "result=%d length=%zu", append_result,
        evbuffer_get_length(buffer));
    trace_bytes("binary-bytes", "data", data, evbuffer_get_length(buffer));

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_pullup(void)
{
    struct evbuffer *buffer = NULL;
    unsigned char *data;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "pullup", "evbuffer_new failed");
    data = evbuffer_pullup(buffer, 0);
    tracef("pullup-empty-zero", "nonnull=%d length=%zu", data != NULL,
        evbuffer_get_length(buffer));
    data = evbuffer_pullup(buffer, -7);
    tracef("pullup-empty-negative", "nonnull=%d length=%zu", data != NULL,
        evbuffer_get_length(buffer));

    REQUIRE(evbuffer_add(buffer, "abcdef", 6) == 0, "pullup",
        "append failed");
    data = evbuffer_pullup(buffer, 0);
    tracef("pullup-zero", "nonnull=%d length=%zu", data != NULL,
        evbuffer_get_length(buffer));
    data = evbuffer_pullup(buffer, -7);
    REQUIRE(data != NULL, "pullup-negative", "negative pullup failed");
    trace_bytes("pullup-negative", "data", data, evbuffer_get_length(buffer));
    data = evbuffer_pullup(buffer, 7);
    tracef("pullup-oversized", "nonnull=%d requested=7 length=%zu",
        data != NULL, evbuffer_get_length(buffer));
    data = evbuffer_pullup(buffer, 3);
    REQUIRE(data != NULL, "pullup-prefix", "prefix pullup failed");
    trace_bytes("pullup-prefix", "data", data, 3);

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_drain(void)
{
    struct evbuffer *buffer = NULL;
    size_t length;
    int drain_result;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "drain", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "abcdef", 6) == 0, "drain-clamped",
        "append failed");
    drain_result = evbuffer_drain(buffer, 999);
    tracef("drain-clamped", "result=%d requested=999 remaining=%zu",
        drain_result, evbuffer_get_length(buffer));
    REQUIRE(drain_result == 0, "drain-clamped", "clamped drain failed");

    REQUIRE(evbuffer_add(buffer, "xyz", 3) == 0, "drain-full",
        "append failed");
    length = evbuffer_get_length(buffer);
    drain_result = evbuffer_drain(buffer, length);
    tracef("drain-full", "result=%d requested=%zu remaining=%zu",
        drain_result, length, evbuffer_get_length(buffer));
    REQUIRE(drain_result == 0, "drain-full", "full drain failed");

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_readln_eol(void)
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
probe_readln_runs(void)
{
    struct evbuffer *buffer = NULL;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-runs", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r\n\n\r\rb", 7) == 0, "readln-runs",
        "ANY run append failed");
    trace_readln(buffer, EVBUFFER_EOL_ANY, "readln-any-run-line");
    trace_readln(buffer, EVBUFFER_EOL_ANY, "readln-any-run-remaining");
    evbuffer_free(buffer);
    buffer = NULL;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-runs", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "a\r\n\r\nb\n", 7) == 0, "readln-runs",
        "CRLF run append failed");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-run-line-1");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-run-line-2");
    trace_readln(buffer, EVBUFFER_EOL_CRLF, "readln-crlf-run-line-3");

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_readln_binary(void)
{
    static const unsigned char input[] = {
        0x61, 0x00, 0xff, 0x80, 0x0a, 0x7f,
    };
    struct evbuffer *buffer = NULL;
    unsigned char *remaining;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-binary", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, input, sizeof input) == 0, "readln-binary",
        "binary append failed");
    trace_readln(buffer, EVBUFFER_EOL_LF, "readln-binary-line");
    remaining = evbuffer_pullup(buffer, -1);
    REQUIRE(remaining != NULL, "readln-binary", "remaining pullup failed");
    trace_bytes("readln-binary-remaining", "data", remaining,
        evbuffer_get_length(buffer));

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_readln_empty_owner(void)
{
    struct evbuffer *buffer = NULL;
    char *line = NULL;
    size_t n_read = 99;
    int result = 0;

    event_set_mem_functions(probe_malloc, probe_realloc, probe_free);
    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-empty-owner", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "\nR", 2) == 0, "readln-empty-owner",
        "append failed");

    reset_allocator_observation();
    line = evbuffer_readln(buffer, &n_read, EVBUFFER_EOL_LF);
    REQUIRE(line != NULL, "readln-empty-owner", "empty line was NULL");
    REQUIRE(n_read == 0 && line[0] == '\0', "readln-empty-owner",
        "empty line contents mismatch");
    caller_free(line);
    line = NULL;
    tracef("readln-empty-owner",
        "nonnull=1 n_read=%zu terminator_nul=1 malloc_calls=%u caller_frees=%u allocator_frees=%u remaining=%zu",
        n_read, allocator_malloc_calls, caller_free_calls,
        allocator_free_calls, evbuffer_get_length(buffer));
    REQUIRE(allocator_malloc_calls == 1 && caller_free_calls == 1,
        "readln-empty-owner", "line allocation ownership was not observed");

cleanup:
    free(line);
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_readln_invalid(void)
{
    struct evbuffer *buffer = NULL;
    char *line;
    size_t n_read;
    int result = 0;

    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-invalid", "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "line\n", 5) == 0, "readln-invalid",
        "append failed");
    n_read = 99;
    line = evbuffer_readln(buffer, &n_read,
        (enum evbuffer_eol_style)99);
    tracef("readln-invalid-eol", "nonnull=%d n_read=%zu remaining=%zu",
        line != NULL, n_read, evbuffer_get_length(buffer));
    REQUIRE(line == NULL && n_read == 0 && evbuffer_get_length(buffer) == 5,
        "readln-invalid-eol", "invalid EOL contract mismatch");

    REQUIRE(evbuffer_drain(buffer, evbuffer_get_length(buffer)) == 0,
        "readln-no-line", "drain failed");
    REQUIRE(evbuffer_add(buffer, "partial", 7) == 0, "readln-no-line",
        "append failed");
    n_read = 99;
    line = evbuffer_readln(buffer, &n_read, EVBUFFER_EOL_LF);
    tracef("readln-no-line", "nonnull=%d n_read=%zu remaining=%zu",
        line != NULL, n_read, evbuffer_get_length(buffer));
    REQUIRE(line == NULL && n_read == 0 && evbuffer_get_length(buffer) == 7,
        "readln-no-line", "no-line contract mismatch");

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_readln_allocation_failure(void)
{
    struct evbuffer *buffer = NULL;
    unsigned char *preserved;
    char *line = NULL;
    size_t n_read = 99;
    int failure_errno;
    int result = 0;

    event_set_mem_functions(probe_malloc, probe_realloc, probe_free);
    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "readln-allocation-failure",
        "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "two line\nrest", 13) == 0,
        "readln-allocation-failure", "append failed");

    reset_allocator_observation();
    fail_next_malloc = 1;
    errno = 0;
    line = evbuffer_readln(buffer, &n_read, EVBUFFER_EOL_LF);
    failure_errno = errno;
    preserved = evbuffer_pullup(buffer, -1);
    REQUIRE(preserved != NULL, "readln-allocation-failure",
        "preserved data pullup failed");
    tracef("readln-allocation-failure",
        "nonnull=%d failure_fired=%u errno=%d n_read=%zu remaining=%zu preserved=%d",
        line != NULL, allocator_failure_fired, failure_errno, n_read,
        evbuffer_get_length(buffer),
        memcmp(preserved, "two line\nrest", 13) == 0);
    REQUIRE(line == NULL && allocator_failure_fired == 1 &&
        failure_errno == ENOMEM && n_read == 0 &&
        evbuffer_get_length(buffer) == 13 &&
        memcmp(preserved, "two line\nrest", 13) == 0,
        "readln-allocation-failure", "failure did not preserve input");

    line = evbuffer_readln(buffer, &n_read, EVBUFFER_EOL_LF);
    REQUIRE(line != NULL, "readln-allocation-retry",
        "readln retry failed");
    trace_bytes("readln-allocation-retry", "line",
        (const unsigned char *)line, n_read);
    tracef("readln-allocation-retry-state",
        "failure_fired=%u remaining=%zu", allocator_failure_fired,
        evbuffer_get_length(buffer));

cleanup:
    free(line);
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_append_allocation_failure(void)
{
    enum { APPEND_LENGTH = 4096 };
    struct evbuffer *buffer = NULL;
    unsigned char *payload = NULL;
    unsigned char *data;
    int append_result;
    int failure_errno;
    int result = 0;

    event_set_mem_functions(probe_malloc, probe_realloc, probe_free);
    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "append-allocation-failure",
        "evbuffer_new failed");
    REQUIRE(evbuffer_add(buffer, "seed", 4) == 0,
        "append-allocation-failure", "seed append failed");
    payload = malloc(APPEND_LENGTH);
    REQUIRE(payload != NULL, "append-allocation-failure",
        "payload allocation failed");
    memset(payload, 0xa5, APPEND_LENGTH);

    reset_allocator_observation();
    fail_next_malloc = 1;
    errno = 0;
    append_result = evbuffer_add(buffer, payload, APPEND_LENGTH);
    failure_errno = errno;
    data = evbuffer_pullup(buffer, -1);
    REQUIRE(data != NULL, "append-allocation-failure",
        "preserved data pullup failed");
    tracef("append-allocation-failure",
        "result=%d failure_fired=%u errno=%d length=%zu preserved=%d",
        append_result, allocator_failure_fired, failure_errno,
        evbuffer_get_length(buffer),
        memcmp(data, "seed", 4) == 0);
    REQUIRE(append_result == -1 && allocator_failure_fired == 1 &&
        failure_errno == ENOMEM && evbuffer_get_length(buffer) == 4 &&
        memcmp(data, "seed", 4) == 0, "append-allocation-failure",
        "failed append changed existing data");

    append_result = evbuffer_add(buffer, payload, APPEND_LENGTH);
    REQUIRE(append_result == 0, "append-allocation-retry",
        "append retry failed");
    data = evbuffer_pullup(buffer, -1);
    REQUIRE(data != NULL, "append-allocation-retry", "pullup failed");
    REQUIRE(memcmp(data, "seed", 4) == 0 &&
        memcmp(data + 4, payload, APPEND_LENGTH) == 0,
        "append-allocation-retry", "retry bytes mismatch");
    tracef("append-allocation-retry",
        "result=%d length=%zu prefix_hex=73656564 tail_hex=%02x%02x%02x%02x",
        append_result, evbuffer_get_length(buffer), data[4096], data[4097],
        data[4098], data[4099]);

cleanup:
    free(payload);
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

static int
probe_zeroappend_allocation_failure(void)
{
    struct evbuffer *buffer = NULL;
    int append_result;
    int failure_errno;
    int result = 0;

    event_set_mem_functions(probe_malloc, probe_realloc, probe_free);
    buffer = evbuffer_new();
    REQUIRE(buffer != NULL, "zeroappend-allocation-failure",
        "evbuffer_new failed");
    reset_allocator_observation();
    fail_next_malloc = 1;
    errno = 0;
    append_result = evbuffer_add(buffer, NULL, 0);
    failure_errno = errno;
    tracef("zeroappend-allocation-failure",
        "fresh_empty=1 result=%d failure_fired=%u errno=%d length=%zu",
        append_result, allocator_failure_fired, failure_errno,
        evbuffer_get_length(buffer));
    REQUIRE(append_result == -1 && allocator_failure_fired == 1 &&
        failure_errno == ENOMEM && evbuffer_get_length(buffer) == 0,
        "zeroappend-allocation-failure",
        "fresh empty zero append did not take allocation failure branch");

    append_result = evbuffer_add(buffer, NULL, 0);
    tracef("zeroappend-allocation-retry",
        "result=%d failure_fired=%u length=%zu", append_result,
        allocator_failure_fired, evbuffer_get_length(buffer));
    REQUIRE(append_result == 0 && allocator_failure_fired == 1 &&
        evbuffer_get_length(buffer) == 0, "zeroappend-allocation-retry",
        "zero append retry failed");

cleanup:
    if (buffer != NULL)
        evbuffer_free(buffer);
    return result;
}

struct probe_case {
    const char *name;
    int (*run)(void);
};

static const struct probe_case probe_cases[] = {
    { "buffer-basics", probe_buffer_basics },
    { "pullup", probe_pullup },
    { "drain", probe_drain },
    { "readln-eol", probe_readln_eol },
    { "readln-runs", probe_readln_runs },
    { "readln-binary", probe_readln_binary },
    { "readln-empty-owner", probe_readln_empty_owner },
    { "readln-invalid", probe_readln_invalid },
    { "readln-allocation-failure", probe_readln_allocation_failure },
    { "append-allocation-failure", probe_append_allocation_failure },
    { "zeroappend-allocation-failure", probe_zeroappend_allocation_failure },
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
        fprintf(stderr, "usage: buffer_contract CASE\n");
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
