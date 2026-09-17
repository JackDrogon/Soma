#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <ncursesw/curses.h>
#include <ncursesw/term.h>

#define MAX_FIELDS 6

static void
fail(size_t line_number, const char *message)
{
	fprintf(stderr, "line %zu: %s\n", line_number, message);
	exit(2);
}

static int
hex_value(unsigned char byte)
{
	if (byte >= '0' && byte <= '9')
		return (byte - '0');
	if (byte >= 'a' && byte <= 'f')
		return (byte - 'a' + 10);
	if (byte >= 'A' && byte <= 'F')
		return (byte - 'A' + 10);
	return (-1);
}

static char *
decode_hex(const char *hex, size_t line_number)
{
	size_t	 length = strlen(hex), i;
	char	*decoded;
	int	 high, low;

	if (length % 2 != 0)
		fail(line_number, "hex field has odd length");
	decoded = malloc(length / 2 + 1);
	if (decoded == NULL)
		fail(line_number, "allocation failed");
	for (i = 0; i < length; i += 2) {
		high = hex_value((unsigned char)hex[i]);
		low = hex_value((unsigned char)hex[i + 1]);
		if (high == -1 || low == -1)
			fail(line_number, "hex field contains a non-hex byte");
		decoded[i / 2] = (char)((high << 4) | low);
		if (decoded[i / 2] == '\0')
			fail(line_number, "hex field contains an embedded NUL");
	}
	decoded[length / 2] = '\0';
	return (decoded);
}

static int
parse_int(const char *text, size_t line_number)
{
	char	*end;
	long	 value;

	errno = 0;
	value = strtol(text, &end, 10);
	if (text[0] == '\0' || end[0] != '\0' || errno == ERANGE ||
	    value < INT_MIN || value > INT_MAX)
		fail(line_number, "invalid decimal integer argument");
	return ((int)value);
}

static size_t
split_fields(char *line, char **fields)
{
	size_t count = 1;
	char *cursor;

	fields[0] = line;
	for (cursor = line; *cursor != '\0'; cursor++) {
		if (*cursor != '\t')
			continue;
		*cursor = '\0';
		if (count == MAX_FIELDS)
			return (MAX_FIELDS + 1);
		fields[count++] = cursor + 1;
	}
	return (count);
}

static void
print_result(const char *name, const char *result)
{
	const unsigned char *byte;

	printf("%s\t", name);
	if (result == NULL) {
		puts("NULL");
		return;
	}
	for (byte = (const unsigned char *)result; *byte != '\0'; byte++)
		printf("%02x", *byte);
	putchar('\n');
}

static void
expand_case(char **fields, size_t count, size_t line_number)
{
	char	*format, *first_string = NULL, *second_string = NULL;
	char	*result;
	int	 first, second, third;

	format = decode_hex(fields[2], line_number);
	if (strcmp(fields[1], "i") == 0) {
		if (count != 4)
			fail(line_number, "signature i requires one argument");
		first = parse_int(fields[3], line_number);
		result = tiparm_s(1, 0, format, first);
	} else if (strcmp(fields[1], "ii") == 0) {
		if (count != 5)
			fail(line_number, "signature ii requires two arguments");
		first = parse_int(fields[3], line_number);
		second = parse_int(fields[4], line_number);
		result = tiparm_s(2, 0, format, first, second);
	} else if (strcmp(fields[1], "iii") == 0) {
		if (count != 6)
			fail(line_number, "signature iii requires three arguments");
		first = parse_int(fields[3], line_number);
		second = parse_int(fields[4], line_number);
		third = parse_int(fields[5], line_number);
		result = tiparm_s(3, 0, format, first, second, third);
	} else if (strcmp(fields[1], "s") == 0) {
		if (count != 4)
			fail(line_number, "signature s requires one argument");
		first_string = decode_hex(fields[3], line_number);
		result = tiparm_s(1, 1, format, first_string);
	} else if (strcmp(fields[1], "ss") == 0) {
		if (count != 5)
			fail(line_number, "signature ss requires two arguments");
		first_string = decode_hex(fields[3], line_number);
		second_string = decode_hex(fields[4], line_number);
		result = tiparm_s(2, 3, format, first_string, second_string);
	} else {
		fail(line_number, "unknown signature");
	}

	print_result(fields[0], result);
	free(second_string);
	free(first_string);
	free(format);
}

int
main(int argc, char **argv)
{
	FILE	*stimuli;
	char	*fields[MAX_FIELDS], *line_end;
	char	 line[4096];
	size_t	 count, line_number = 0;

	if (argc != 2) {
		fprintf(stderr, "usage: %s STIMULI\n", argv[0]);
		return (2);
	}
	if (strncmp(curses_version(), "ncurses 6.6", 11) != 0) {
		fprintf(stderr, "unexpected ncurses runtime: %s\n", curses_version());
		return (2);
	}
	stimuli = fopen(argv[1], "r");
	if (stimuli == NULL) {
		perror(argv[1]);
		return (2);
	}
	while (fgets(line, sizeof line, stimuli) != NULL) {
		line_number++;
		line_end = strchr(line, '\n');
		if (line_end == NULL && !feof(stimuli))
			fail(line_number, "stimulus line is too long");
		if (line_end != NULL)
			*line_end = '\0';
		if (line[0] == '\0' || line[0] == '#')
			continue;
		count = split_fields(line, fields);
		if (count < 4 || count > MAX_FIELDS)
			fail(line_number, "invalid TSV field count");
		expand_case(fields, count, line_number);
	}
	if (ferror(stimuli)) {
		perror(argv[1]);
		return (2);
	}
	if (fclose(stimuli) != 0) {
		perror(argv[1]);
		return (2);
	}
	return (0);
}
